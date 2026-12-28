//! The client library against a real server on a local port, with the two kinds of
//! device key in use: a software Ed25519 key (CLI) and a P-256 key like the Mac's Secure
//! Enclave key.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use keystead_client::http::Client;
use keystead_client::profile::KitChangeEnd;
use keystead_client::{
    DeviceSetupLine, DeviceSigner, EditOutcome, ImportedLogin, JoiningDevice, NewAccount,
    RecoveryLine, ShareWith, SharedMany, Vault, Waited, check_recovery_kit, claim_recovery, join,
    kit_devices_while_locked, recover, setup, takes_software_devices,
};
use keystead_core::api::{
    AddedWith, ApprovalRequest, EscrowRequest, KeyStorage, PutItemRequest, Role, RoleRequest,
};
use keystead_core::directory::{DirectoryEntry, escrow_consent};
use keystead_core::encoding::Bytes;
use keystead_core::groups::GroupKeyring;
use keystead_core::ids::{DeviceId, ItemId, UserId};
use keystead_core::items::{Details, EncryptedItem, ItemVersion, Overview, Related};
use keystead_core::keys::{
    AccountKeys, AccountSecret, DeviceKeyScheme, DevicePublicKey, SoftwareDeviceKey,
};
use keystead_server::AppState;
use p256::ecdsa::signature::Signer as _;

/// Signs like a Secure Enclave key: ECDSA P-256, SEC1 public key, raw r‖s signature.
struct P256Signer(p256::ecdsa::SigningKey);

impl DeviceSigner for P256Signer {
    fn public_key(&self) -> DevicePublicKey {
        DevicePublicKey {
            scheme: DeviceKeyScheme::EcdsaP256Sha256,
            key: Bytes(
                self.0
                    .verifying_key()
                    .to_sec1_point(false)
                    .as_bytes()
                    .to_vec(),
            ),
        }
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes> {
        let signature: p256::ecdsa::Signature = self.0.sign(message);
        Ok(Bytes(signature.to_bytes().to_vec()))
    }
}

struct Fixture {
    _runtime: tokio::runtime::Runtime,
    state: AppState,
    url: String,
    setup_code: String,
    root: PathBuf,
    /// While set, the server answers as one before 0.24.0, without personal settings.
    before_settings: Arc<AtomicBool>,
    /// While set, the server answers as one before 0.31.0, which can't wait for changes.
    before_waiting: Arc<AtomicBool>,
    /// While set, the server's health says it's one before 0.32.0, which keeps no signed
    /// roles for logins shared directly.
    before_item_roles: Arc<AtomicBool>,
    /// How many times anyone has fetched `/v1/sync`.
    syncs: Arc<AtomicU32>,
    /// While set, giving a folder's key or a group's secret to someone answers 503, as a
    /// server that's away would.
    restores_fail: Arc<AtomicBool>,
    /// How many logins anyone has saved one at a time (`PUT /v1/items/{id}`).
    single_saves: Arc<AtomicU32>,
    /// Requests to these paths are done, but their answer is lost once, after letting the
    /// given number through, as when a proxy in front of a slow server gives up waiting
    /// (504).
    lost_answers: LostAnswers,
}

type LostAnswers = Arc<std::sync::Mutex<Vec<(String, u32)>>>;

/// Does the request, then loses its answer, once for each path asked; one asked for as
/// "!path" never gets to the server.
async fn losing_answers(
    axum::extract::State(lost): axum::extract::State<LostAnswers>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path().to_owned();
    {
        let mut lost = lost.lock().unwrap();
        let never = format!("!{path}");
        if let Some(at) = lost.iter().position(|(kept, _)| *kept == never) {
            lost.remove(at);
            return axum::http::StatusCode::BAD_GATEWAY.into_response();
        }
    }
    let response = next.run(request).await;
    let mut lost = lost.lock().unwrap();
    if let Some(at) = lost.iter().position(|(kept, _)| *kept == path) {
        if lost[at].1 > 0 {
            lost[at].1 -= 1;
        } else {
            lost.remove(at);
            return axum::http::StatusCode::GATEWAY_TIMEOUT.into_response();
        }
    }
    response
}

/// Counts requests for `/v1/sync`, and logins saved one at a time.
async fn count_requests(
    axum::extract::State((syncs, single_saves)): axum::extract::State<(
        Arc<AtomicU32>,
        Arc<AtomicU32>,
    )>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path();
    if path == "/v1/sync" {
        syncs.fetch_add(1, Ordering::Relaxed);
    }
    if request.method() == axum::http::Method::PUT
        && path
            .strip_prefix("/v1/items/")
            .is_some_and(|rest| !rest.contains('/'))
    {
        single_saves.fetch_add(1, Ordering::Relaxed);
    }
    next.run(request).await
}

/// Answers `/v1/health` as a server before 0.32.0 would, while asked to: it keeps folders'
/// signed roles, but not those of logins shared directly.
async fn as_before_item_roles(
    axum::extract::State(before): axum::extract::State<Arc<AtomicBool>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let health = request.uri().path() == "/v1/health";
    let response = next.run(request).await;
    if !health || !before.load(Ordering::Relaxed) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["membership"] = 2.into();
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    axum::response::Response::from_parts(
        parts,
        axum::body::Body::from(serde_json::to_vec(&json).unwrap()),
    )
}

/// Answers `/v1/settings` as a server before 0.24.0 would, while asked to: 404, once the
/// request's body is in. A reply sent while it's still arriving closes the connection with
/// unread data, which resets it: the client can lose the reply, or find the connection
/// dead on its next request, which made the tests that use this fail now and then.
async fn as_before_settings(
    axum::extract::State(before): axum::extract::State<Arc<AtomicBool>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if before.load(Ordering::Relaxed) && request.uri().path() == "/v1/settings" {
        let _ = axum::body::to_bytes(request.into_body(), usize::MAX).await;
        return axum::http::StatusCode::NOT_FOUND.into_response();
    }
    next.run(request).await
}

/// Fails giving folder keys and group secrets back, while asked to.
async fn failing_restores(
    axum::extract::State(failing): axum::extract::State<Arc<AtomicBool>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path();
    if failing.load(Ordering::Relaxed)
        && request.method() == axum::http::Method::PUT
        && path.contains("/members/")
        && (path.ends_with("/key") || path.ends_with("/secret"))
    {
        // Read first, as a server does, so the connection stays usable.
        let _ = axum::body::to_bytes(request.into_body(), usize::MAX).await;
        return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    next.run(request).await
}

/// Answers `/v1/sync/wait` as a server before 0.31.0 would, while asked to.
async fn as_before_waiting(
    axum::extract::State(before): axum::extract::State<Arc<AtomicBool>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if before.load(Ordering::Relaxed) && request.uri().path() == "/v1/sync/wait" {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    }
    next.run(request).await
}

impl Fixture {
    fn start() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "keystead-client-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (state, setup_code, listener) = runtime.block_on(async {
            // The owner's change of their kit waits no time here, as on a throwaway server.
            let state = AppState::open(&root.join("server.sqlite"))
                .await
                .unwrap()
                .with_owner_change_wait(0);
            let code = state.pending_setup_code().await.unwrap().unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            (state, code, listener)
        });
        let url = format!("http://{}", listener.local_addr().unwrap());
        let before_settings = Arc::new(AtomicBool::new(false));
        let before_waiting = Arc::new(AtomicBool::new(false));
        let before_item_roles = Arc::new(AtomicBool::new(false));
        let syncs = Arc::new(AtomicU32::new(0));
        let single_saves = Arc::new(AtomicU32::new(0));
        let restores_fail = Arc::new(AtomicBool::new(false));
        let lost_answers = Arc::new(std::sync::Mutex::new(Vec::new()));
        let router = keystead_server::router(state.clone())
            .layer(axum::middleware::from_fn_with_state(
                lost_answers.clone(),
                losing_answers,
            ))
            .layer(axum::middleware::from_fn_with_state(
                restores_fail.clone(),
                failing_restores,
            ))
            .layer(axum::middleware::from_fn_with_state(
                (syncs.clone(), single_saves.clone()),
                count_requests,
            ))
            .layer(axum::middleware::from_fn_with_state(
                before_item_roles.clone(),
                as_before_item_roles,
            ))
            .layer(axum::middleware::from_fn_with_state(
                before_settings.clone(),
                as_before_settings,
            ))
            .layer(axum::middleware::from_fn_with_state(
                before_waiting.clone(),
                as_before_waiting,
            ));
        runtime.spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self {
            _runtime: runtime,
            state,
            url,
            setup_code,
            root,
            before_settings,
            before_waiting,
            before_item_roles,
            syncs,
            restores_fail,
            single_saves,
            lost_answers,
        }
    }

    /// Loses the answer to the next request to `path`, after the server has done it.
    fn lose_answer(&self, path: &str) {
        self.lose_answer_after(path, 0);
    }

    /// Loses the next request to `path` before the server gets it.
    fn lose_request(&self, path: &str) {
        self.lose_answer(&format!("!{path}"));
    }

    /// Loses the answer to a request to `path` after `passed` more have gone through.
    fn lose_answer_after(&self, path: &str, passed: u32) {
        self.lost_answers
            .lock()
            .unwrap()
            .push((path.to_owned(), passed));
    }

    /// Changes the server's database behind its back, as a server that lies would have
    /// its lists say something its members never agreed to.
    fn lie(&self, sql: &str) {
        let path = self.root.join("server.sqlite");
        self._runtime.block_on(async {
            let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
            let pool = sqlx::SqlitePool::connect_with(options).await.unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
        });
        self.state.invalidate_caches();
    }

    /// Reads one text value from the server's database.
    fn read(&self, sql: &str) -> String {
        let path = self.root.join("server.sqlite");
        self._runtime.block_on(async {
            let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
            let pool = sqlx::SqlitePool::connect_with(options).await.unwrap();
            let value: String = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(&pool)
                .await
                .unwrap();
            pool.close().await;
            value
        })
    }

    fn profile(&self, who: &str) -> PathBuf {
        self.root.join(who).join("profile.json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_secure_enclave_style_device_joins_and_syncs() {
    let fixture = Fixture::start();

    let alice_secret = AccountSecret::generate();
    let mut alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &alice_secret,
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let invite = alice.invite("Bob").unwrap();

    let bob_secret = AccountSecret::generate();
    let bob_signer: Arc<dyn DeviceSigner> = Arc::new(P256Signer(enclave_key()));
    let bob = join(
        &fixture.profile("bob"),
        NewAccount {
            server: &invite.server,
            secret: &bob_secret,
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: bob_signer.clone(),
        },
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )
    .unwrap();
    let bob_identity = bob.whoami();
    drop(bob);

    alice
        .approve(bob_identity.user_id, &bob_identity.fingerprint)
        .unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_identity.user_id, Role::Edit)
        .unwrap();
    alice
        .add(
            Some("Production"),
            Overview {
                name: "AWS root".into(),
                ..Overview::default()
            },
            Details {
                password: "s3cret".into(),
                notes: String::new(),
                otp: String::new(),
                fields: Vec::new(),
            },
        )
        .unwrap();

    // Bob unlocks again later, as the app does: from the saved profile and his secret.
    let mut bob = Vault::open(&fixture.profile("bob"), &bob_secret, bob_signer).unwrap();
    let summary = bob.sync().unwrap();
    assert_eq!(summary.rejected, 0);
    let rows = bob.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "AWS root");
    assert_eq!(bob.open_item(rows[0].id).unwrap().1.password, "s3cret");

    let outcome = bob.edit(rows[0].id, "rotated").unwrap();
    assert!(matches!(outcome, EditOutcome::Saved { version: 2 }));
    alice.sync().unwrap();
    assert_eq!(alice.open_item(rows[0].id).unwrap().1.password, "rotated");
}

#[test]
fn opening_with_the_wrong_secret_cannot_read_items() {
    let fixture = Fixture::start();
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let mut alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &secret,
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: signer.clone(),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    alice.create_folder("Personal").unwrap();
    drop(alice);

    let impostor = Vault::open(
        &fixture.profile("alice"),
        &AccountSecret::generate(),
        signer,
    )
    .unwrap();
    assert!(impostor.folders().is_err());
}

#[test]
fn a_recovery_kit_brings_an_account_back_on_a_new_device() {
    let fixture = Fixture::start();
    let enclave = || -> Arc<dyn DeviceSigner> { Arc::new(P256Signer(enclave_key())) };

    // Alice owns the server from her Mac and shares a folder with Bob.
    let alice_secret = AccountSecret::generate();
    let old_mac = enclave();
    let mut alice = setup(
        &fixture.profile("alice-old"),
        NewAccount {
            server: &fixture.url,
            secret: &alice_secret,
            device_id: DeviceId::random(),
            device_name: "Alice's old Mac",
            signer: old_mac.clone(),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let owner_fingerprint = alice.whoami().owner_fingerprint;
    assert_eq!(owner_fingerprint, alice.whoami().fingerprint);
    alice.create_folder("Production").unwrap();
    alice
        .add(
            Some("Production"),
            Overview {
                name: "AWS root".into(),
                ..Overview::default()
            },
            Details {
                password: "s3cret".into(),
                notes: String::new(),
                otp: String::new(),
                fields: Vec::new(),
            },
        )
        .unwrap();
    drop(alice);

    // Her Mac is gone; she has the words from her recovery kit.
    let words = alice_secret.recovery_words();
    let secret = AccountSecret::from_recovery_words(&words).unwrap();
    let new_device = |name| NewAccount {
        server: &fixture.url,
        secret: &secret,
        device_id: DeviceId::random(),
        device_name: name,
        signer: enclave(),
    };

    // A kit with the wrong owner fingerprint is refused, and nothing is saved.
    let error = recover(
        &fixture.profile("alice-wrong"),
        new_device("Alice's new Mac"),
        Some("0000-0000-0000-0000-0000"),
    )
    .err()
    .unwrap();
    assert!(format!("{error:#}").contains("Don't trust this server"));
    assert!(!fixture.profile("alice-wrong").exists());

    // She's the owner, so the owner's fingerprint can be left out: it's her own.
    let mut alice = recover(
        &fixture.profile("alice-new"),
        new_device("Alice's new Mac"),
        None,
    )
    .unwrap();
    let me = alice.whoami();
    assert!(me.is_owner);
    assert_eq!(me.fingerprint, owner_fingerprint);
    alice.sync().unwrap();
    assert_eq!(alice.folders().unwrap(), ["Production"]);
    let rows = alice.list().unwrap();
    assert_eq!(rows[0].name, "AWS root");
    assert_eq!(alice.open_item(rows[0].id).unwrap().1.password, "s3cret");

    // Both Macs are listed; removing the old one locks it out.
    let devices = alice.devices().unwrap();
    assert_eq!(devices.len(), 2);
    let current = devices.iter().find(|device| device.current).unwrap();
    assert_eq!(current.name, "Alice's new Mac");
    let old = devices.iter().find(|device| !device.current).unwrap();
    assert_eq!(old.name, "Alice's old Mac");
    assert!(
        alice.remove_device(current.id).is_err(),
        "can't remove itself"
    );
    alice.remove_device(old.id).unwrap();
    assert_eq!(alice.devices().unwrap().len(), 1);
    let mut stolen = Vault::open(&fixture.profile("alice-old"), &alice_secret, old_mac).unwrap();
    assert!(stolen.sync().is_err());

    // She's still the owner: she can invite. Bob joins, but recovering his account needs
    // the owner's fingerprint: without it, nothing is registered or saved.
    let invite = alice.invite("Bob").unwrap();
    let bob_secret = AccountSecret::generate();
    let bob_account = |device_name| NewAccount {
        server: &fixture.url,
        secret: &bob_secret,
        device_id: DeviceId::random(),
        device_name,
        signer: enclave(),
    };
    let mut first = join(
        &fixture.profile("bob"),
        bob_account("Bob's Mac"),
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )
    .unwrap();
    let error = recover(
        &fixture.profile("bob-new"),
        bob_account("Bob's new Mac"),
        None,
    )
    .err()
    .unwrap();
    assert!(
        format!("{error:#}").contains("isn't the owner"),
        "{error:#}"
    );
    assert!(!fixture.profile("bob-new").exists());
    // Nor before the owner has approved him: until then, nothing says the account behind
    // a secret is his and not one the server made up. The device comes off again.
    let error = recover(
        &fixture.profile("bob-new"),
        bob_account("Bob's new Mac"),
        Some(&owner_fingerprint),
    )
    .err()
    .unwrap();
    assert!(
        format!("{error:#}").contains("hasn't approved this account yet"),
        "{error:#}"
    );
    assert!(!fixture.profile("bob-new").exists());
    assert_eq!(first.devices().unwrap().len(), 1);
    let identity = first.whoami();
    alice
        .approve(identity.user_id, &identity.fingerprint)
        .unwrap();
    let mut bob = recover(
        &fixture.profile("bob-new"),
        bob_account("Bob's new Mac"),
        Some(&owner_fingerprint),
    )
    .unwrap();
    assert_eq!(bob.devices().unwrap().len(), 2);

    // Alice signs out on her new Mac: the server forgets it and its profile is gone.
    assert_eq!(alice.sign_out().unwrap(), None);
    assert!(!fixture.profile("alice-new").exists());
    assert_eq!(
        bob.devices().unwrap().len(),
        2,
        "Bob's devices are untouched"
    );
}

fn login(name: &str, password: &str) -> (Overview, Details) {
    (
        Overview {
            name: name.into(),
            ..Overview::default()
        },
        Details {
            password: password.into(),
            notes: String::new(),
            otp: String::new(),
            fields: Vec::new(),
        },
    )
}

/// A team on a fresh server: Alice the owner, Bob approved, and Carol, who has joined but
/// isn't approved. Returns each vault and Alice's secret and signer.
struct Team {
    alice: Vault,
    bob: Vault,
    carol: Vault,
    alice_secret: AccountSecret,
    alice_signer: Arc<dyn DeviceSigner>,
    bob_secret: AccountSecret,
    bob_signer: Arc<dyn DeviceSigner>,
}

fn team(fixture: &Fixture) -> Team {
    let alice_secret = AccountSecret::generate();
    let alice_signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let mut alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &alice_secret,
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: alice_signer.clone(),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let mut member = |name: &str| {
        let invite = alice.invite(name).unwrap();
        let secret = AccountSecret::generate();
        let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
        let vault = join(
            &fixture.profile(name),
            NewAccount {
                server: &invite.server,
                secret: &secret,
                device_id: DeviceId::random(),
                device_name: "Test device",
                signer: signer.clone(),
            },
            &invite.token,
            &invite.owner_fingerprint,
            None,
        )
        .unwrap();
        (vault, secret, signer)
    };
    let (bob, bob_secret, bob_signer) = member("Bob");
    let (carol, _, _) = member("Carol");
    let bob_identity = bob.whoami();
    alice
        .approve(bob_identity.user_id, &bob_identity.fingerprint)
        .unwrap();
    Team {
        alice,
        bob,
        carol,
        alice_secret,
        alice_signer,
        bob_secret,
        bob_signer,
    }
}

/// A device that says a password alone protects its keys, as a PC without a TPM does.
struct PasswordOnly(SoftwareDeviceKey);

impl DeviceSigner for PasswordOnly {
    fn public_key(&self) -> DevicePublicKey {
        self.0.public()
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes> {
        Ok(self.0.sign(message))
    }

    fn key_storage(&self) -> Option<KeyStorage> {
        Some(KeyStorage::Password)
    }
}

#[test]
fn a_device_without_a_security_chip_joins_only_where_the_owner_takes_them() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(PasswordOnly(SoftwareDeviceKey::generate()));
    let invite = alice.invite("Dana").unwrap();
    let join_at = |server: &str| {
        join(
            &fixture.profile("Dana"),
            NewAccount {
                server,
                secret: &secret,
                device_id: DeviceId::random(),
                device_name: "Dana's old PC",
                signer: signer.clone(),
            },
            &invite.token,
            &invite.owner_fingerprint,
            None,
        )
    };
    let refused = |server: &str| format!("{:#}", join_at(server).err().unwrap());
    assert_eq!(takes_software_devices(&fixture.url).unwrap(), Some(false));
    assert!(refused(&fixture.url).contains("owner can allow them"));

    // An older server doesn't know them, and would add one without anyone knowing.
    let older = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", older.local_addr().unwrap());
    let answering = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = older.accept().unwrap();
            let mut asked = [0u8; 2048];
            let read = std::io::Read::read(&mut stream, &mut asked).unwrap();
            assert!(asked[..read].starts_with(b"GET /v1/health "));
            let body = r#"{"status":"ok","version":"0.54.0"}"#;
            let answer = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            std::io::Write::write_all(&mut stream, answer.as_bytes()).unwrap();
        }
    });
    assert_eq!(takes_software_devices(&address).unwrap(), None);
    assert!(refused(&address).contains("update it to 0.55.0"));
    answering.join().unwrap();

    alice.take_software_devices(true).unwrap();
    let mut dana = join_at(&fixture.url).unwrap();
    let dana_id = dana.whoami().user_id;
    let devices = alice.software_devices().unwrap().unwrap();
    assert!(devices.allowed);
    assert_eq!(devices.people, [dana_id]);
    assert!(dana.devices().unwrap()[0].password_only);
    assert!(!alice.devices().unwrap()[0].password_only);
    assert!(dana.software_devices().is_err(), "only the owner sees who");
    assert!(dana.take_software_devices(false).is_err());
}

/// With only a Recovery Kit and a PC without a security chip left, the owner still gets back
/// in, as nobody else could allow it; anyone else needs the owner's say.
#[test]
fn the_owner_recovers_on_a_device_without_a_security_chip_either_way() {
    let fixture = Fixture::start();
    let secret = AccountSecret::generate();
    let alice_signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let account = |secret, signer: Arc<dyn DeviceSigner>, device_name| NewAccount {
        server: &fixture.url,
        secret,
        device_id: DeviceId::random(),
        device_name,
        signer,
    };
    let mut alice = setup(
        &fixture.profile("Alice"),
        account(&secret, alice_signer, "Alice's Mac"),
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let invite = alice.invite("Bob").unwrap();
    let bobs = AccountSecret::generate();
    join(
        &fixture.profile("Bob"),
        account(&bobs, Arc::new(SoftwareDeviceKey::generate()), "Bob's Mac"),
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )
    .unwrap();

    let without_chip =
        || -> Arc<dyn DeviceSigner> { Arc::new(PasswordOnly(SoftwareDeviceKey::generate())) };
    let refused = recover(
        &fixture.profile("Bob again"),
        account(&bobs, without_chip(), "Bob's old PC"),
        Some(&invite.owner_fingerprint),
    );
    assert!(format!("{:#}", refused.err().unwrap()).contains("owner can allow them"));

    let mut back = recover(
        &fixture.profile("Alice again"),
        account(&secret, without_chip(), "Alice's old PC"),
        None,
    )
    .unwrap();
    let software = back.software_devices().unwrap().unwrap();
    assert!(!software.allowed, "the team's setting stays as it was");
    assert_eq!(software.people, [back.whoami().user_id]);
}

#[test]
fn a_login_outside_folders_is_private_until_shared() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    let (overview, details) = login("Bank", "s3cret");
    let bank = alice.add(None, overview, details).unwrap();
    let rows = alice.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].folder, None);
    assert_eq!(rows[0].owner, None);
    assert!(rows[0].shared_with.is_empty());
    assert!(!rows[0].shared_with_me);
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());

    // Only approved people, once each, and not yourself.
    let carol_id = carol.whoami().user_id;
    let error = alice.share_item(bank, carol_id, Role::Edit).unwrap_err();
    assert!(format!("{error:#}").contains("isn't approved"), "{error:#}");
    let me = alice.whoami().user_id;
    assert!(alice.share_item(bank, me, Role::Edit).is_err());
    assert_eq!(alice.share_item(bank, bob_id, Role::Edit).unwrap(), "Bob");
    assert!(alice.share_item(bank, bob_id, Role::Edit).is_err());
    assert_eq!(alice.list().unwrap()[0].shared_with, ["Bob"]);

    bob.sync().unwrap();
    let rows = bob.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].shared_with_me);
    assert_eq!(rows[0].owner.as_deref(), Some("Alice"));
    assert!(rows[0].shared_with.is_empty());
    assert_eq!(bob.open_item(bank).unwrap().1.password, "s3cret");

    // Bob can change it, and Alice gets his change.
    assert!(matches!(
        bob.edit(bank, "rotated").unwrap(),
        EditOutcome::Saved { version: 3 }
    ));
    alice.sync().unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.password, "rotated");
}

#[test]
fn one_login_from_a_folder_can_be_shared_alone() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("Database", "db-pass");
    alice.add(Some("Production"), overview, details).unwrap();

    // A login saved by Keystead 0.1, in the old format, straight through the API.
    let keys = AccountKeys::derive(&alice_secret);
    let none = GroupKeyring::default();
    let folder_id = alice
        .profile()
        .find_folder(&keys, &none, "Production")
        .unwrap();
    let folder_key = alice.profile().folder_key(&keys, &none, folder_id).unwrap();
    let (overview, details) = login("AWS root", "aws-pass");
    let old = EncryptedItem::seal_format_1(
        ItemVersion {
            id: ItemId::random(),
            folder_id: Some(folder_id),
            owner: None,
            version: 1,
            author: alice.whoami().user_id,
        },
        &folder_key,
        &keys,
        &overview,
        &details,
    )
    .unwrap();
    let mut client = Client::new(&fixture.url);
    client
        .sign_in(alice.profile().device_id, alice_signer.as_ref())
        .unwrap();
    let _: EncryptedItem = client
        .put(
            &format!("/v1/items/{}", old.id),
            &PutItemRequest {
                base_version: None,
                item: old.clone(),
                roles: Vec::new(),
                group_roles: Vec::new(),
                password_changed: false,
                entry: None,
            },
        )
        .unwrap();
    alice.sync().unwrap();
    assert_eq!(alice.open_item(old.id).unwrap().1.password, "aws-pass");

    // Sharing it converts it to the new format with a key of its own, in one version.
    alice.share_item(old.id, bob_id, Role::Edit).unwrap();
    let saved = &alice.profile().items[&old.id];
    assert_eq!((saved.format, saved.version), (2, 2));

    // Bob gets that login, not the folder or its other login.
    bob.sync().unwrap();
    let rows = bob.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "AWS root");
    assert_eq!(rows[0].folder, None);
    assert!(rows[0].shared_with_me);
    assert!(bob.folders().unwrap().is_empty());
    assert_eq!(bob.open_item(old.id).unwrap().1.password, "aws-pass");

    // Alice still sees both in the folder, and who the one is shared with.
    let rows = alice.list().unwrap();
    assert!(
        rows.iter()
            .all(|row| row.folder.as_deref() == Some("Production"))
    );
    let aws = rows.iter().find(|row| row.name == "AWS root").unwrap();
    assert_eq!(aws.shared_with, ["Bob"]);

    // Deleting removes it for everyone who could open it; after that it can't be saved.
    alice.delete(old.id).unwrap();
    assert!(alice.list().unwrap().iter().all(|row| row.id != old.id));
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());
    let (overview, details) = login("AWS root", "back");
    assert!(alice.update(old.id, &overview, &details).is_err());

    // A login still in the old format can be deleted too.
    let (overview, details) = login("Legacy", "pw");
    let legacy = EncryptedItem::seal_format_1(
        ItemVersion {
            id: ItemId::random(),
            folder_id: Some(folder_id),
            owner: None,
            version: 1,
            author: alice.whoami().user_id,
        },
        &folder_key,
        &keys,
        &overview,
        &details,
    )
    .unwrap();
    let _: EncryptedItem = client
        .put(
            &format!("/v1/items/{}", legacy.id),
            &PutItemRequest {
                base_version: None,
                item: legacy.clone(),
                roles: Vec::new(),
                group_roles: Vec::new(),
                password_changed: false,
                entry: None,
            },
        )
        .unwrap();
    alice.sync().unwrap();
    assert!(matches!(
        alice.delete(legacy.id).unwrap(),
        EditOutcome::Saved { version: 2 }
    ));
    assert!(alice.list().unwrap().iter().all(|row| row.name != "Legacy"));

    // Editing every field keeps the folder and who it's shared with; a name is required.
    let database = alice
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Database")
        .unwrap();
    let (mut overview, mut details) = alice.open_item(database.id).unwrap();
    overview.name = "Database (prod)".into();
    overview.url = "postgres://db.example.com".into();
    details.notes = "Rotated monthly".into();
    assert!(matches!(
        alice.update(database.id, &overview, &details).unwrap(),
        EditOutcome::Saved { version: 2 }
    ));
    let (overview, details) = alice.open_item(database.id).unwrap();
    assert_eq!(overview.name, "Database (prod)");
    assert_eq!(details.notes, "Rotated monthly");
    assert_eq!(details.password, "db-pass");
    assert!(
        alice
            .update(database.id, &Overview::default(), &details)
            .is_err()
    );
}

/// A random P-256 key, like a Mac's Secure Enclave key: from random bytes, as one out of
/// range is all but impossible (and tried again).
fn enclave_key() -> p256::ecdsa::SigningKey {
    loop {
        if let Ok(key) = p256::ecdsa::SigningKey::from_slice(AccountSecret::generate().as_bytes()) {
            return key;
        }
    }
}

#[test]
fn someone_removed_from_a_folder_cant_read_what_is_saved_afterwards() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        bob_secret,
        ..
    } = team(&fixture);
    let (bob_id, carol_id) = (bob.whoami().user_id, carol.whoami().user_id);
    let carol_identity = carol.whoami();
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    let (overview, details) = login("Database", "db-pass");
    let database = alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    carol.sync().unwrap();
    let folder_id = alice.profile().items[&database].folder_id.unwrap();
    // What Bob holds before he's removed: the folder's key, and his account keys.
    let bob_keys = AccountKeys::derive(&bob_secret);
    let bobs_old_key = bob
        .profile()
        .folder_key(&bob_keys, &GroupKeyring::default(), folder_id)
        .unwrap();

    // Carol, a viewer, can read but not change, share or remove.
    assert_eq!(carol.list().unwrap()[0].role, Role::View);
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-pass");
    assert!(carol.edit(database, "mine").is_err());
    assert!(
        carol
            .share_folder("Production", bob_id, Role::View)
            .is_err()
    );
    assert!(carol.remove_from_folder("Production", bob_id).is_err());
    let members = alice.folder_members("Production").unwrap();
    let roles: Vec<(UserId, Role)> = members.iter().map(|m| (m.user_id, m.role)).collect();
    assert_eq!(
        roles,
        [
            (alice.whoami().user_id, Role::Manage),
            (bob_id, Role::Edit),
            (carol_id, Role::View)
        ]
    );

    // Alice removes Bob: the folder gets a new key at once.
    alice.remove_from_folder("Production", bob_id).unwrap();
    assert_eq!(alice.profile().folders[&folder_id].generation, 1);
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());
    assert!(bob.folders().unwrap().is_empty());

    // Carol still opens the login saved under the old key, through the chain.
    carol.sync().unwrap();
    assert_eq!(carol.profile().folders[&folder_id].generation, 1);
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-pass");
    assert_eq!(carol.folders().unwrap(), ["Production"]);

    // Alice changes the password: even holding the old folder key, Bob can't open it.
    alice.edit(database, "rotated").unwrap();
    let new_version = alice.profile().items[&database].clone();
    assert!(
        new_version
            .unlock(Some(&bobs_old_key), &bob_keys, bob_id)
            .is_err()
    );
    carol.sync().unwrap();
    assert_eq!(carol.open_item(database).unwrap().1.password, "rotated");

    // Carol leaves; the next sync of Alice, the manager, gives the folder a new key again.
    carol.remove_from_folder("Production", carol_id).unwrap();
    assert!(carol.list().unwrap().is_empty());
    let summary = alice.sync().unwrap();
    assert_eq!((summary.rekeyed, summary.rekey_problems.len()), (1, 0));
    assert_eq!(alice.profile().folders[&folder_id].generation, 2);
    assert_eq!(alice.open_item(database).unwrap().1.password, "rotated");
}

#[test]
fn roles_on_a_login_and_removing_someone_from_the_team() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let (overview, details) = login("Bank", "s3cret");
    let bank = alice.add(None, overview, details).unwrap();

    // Shared with Bob to view: he can open it but not change it.
    alice.share_item(bank, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].role, Role::View);
    assert!(bob.edit(bank, "mine").is_err());
    let people: Vec<(UserId, Role)> = alice
        .item_people(bank)
        .unwrap()
        .iter()
        .map(|person| (person.user_id, person.role))
        .collect();
    assert_eq!(
        people,
        [(alice.whoami().user_id, Role::Manage), (bob_id, Role::View)]
    );

    // Made an editor, he can change it, but not share it or take anyone's copy away.
    alice.set_item_role(bank, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    assert!(matches!(
        bob.edit(bank, "bobs").unwrap(),
        EditOutcome::Saved { .. }
    ));
    assert!(bob.unshare_item(bank, bob_id).is_err());

    // Alice takes his copy away; his devices drop it.
    alice.sync().unwrap();
    alice.unshare_item(bank, bob_id).unwrap();
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());

    // Shared again, then Bob is removed from the team: his device stops working, he's
    // marked removed, and nobody can share with him again.
    alice.share_item(bank, bob_id, Role::Edit).unwrap();
    assert_eq!(alice.remove_user(bob_id).unwrap(), "Bob");
    assert!(bob.sync().is_err());
    let users = alice.users().unwrap();
    assert!(
        users
            .iter()
            .any(|user| user.user_id == bob_id && user.removed)
    );
    let error = alice.share_item(bank, bob_id, Role::View).unwrap_err();
    assert!(format!("{error:#}").contains("removed"), "{error:#}");
    // His past copy is gone from the login the next time it's saved.
    alice.edit(bank, "after-bob").unwrap();
    let saved = &alice.profile().items[&bank];
    assert!(saved.keys.people.is_empty());
}

#[test]
fn groups_share_folders_and_logins_and_lose_access_when_someone_leaves() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();

    // Only the owner makes groups, each with its own name.
    assert!(bob.create_group("Ops", &[]).is_err());
    let group_id = alice.create_group("Ops", &[bob_id]).unwrap();
    assert!(alice.create_group("Ops", &[]).is_err());

    // A folder and a login shared with the group reach Bob, with the group's roles.
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("Database", "db-pass");
    let database = alice.add(Some("Production"), overview, details).unwrap();
    let folder_id = alice.profile().items[&database].folder_id.unwrap();
    alice
        .share_folder_with_group("Production", "Ops", Role::Edit)
        .unwrap();
    let (overview, details) = login("Pager", "pager-pass");
    let pager = alice.add(None, overview, details).unwrap();
    alice
        .share_item_with_group(pager, "Ops", Role::View)
        .unwrap();
    assert_eq!(alice.profile().items[&pager].format, 3);
    bob.sync().unwrap();
    assert_eq!(bob.open_item(database).unwrap().1.password, "db-pass");
    assert_eq!(bob.open_item(pager).unwrap().1.password, "pager-pass");
    let rows = bob.list().unwrap();
    let row = |id: ItemId| rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row(database).role, Role::Edit);
    assert_eq!(row(pager).role, Role::View);
    assert_eq!(row(pager).shared_with_groups, ["Ops"]);
    assert!(matches!(
        bob.edit(database, "db-2").unwrap(),
        EditOutcome::Saved { .. }
    ));
    assert!(bob.edit(pager, "mine").is_err());
    let groups = bob.groups();
    assert_eq!(groups[0].name, "Ops");
    assert!(groups[0].member && !groups[0].can_manage);
    let (_, shares) = alice.folder_sharing("Production").unwrap();
    assert_eq!(
        shares
            .iter()
            .map(|share| (share.name.as_str(), share.role))
            .collect::<Vec<_>>(),
        [("Ops", Role::Edit)]
    );

    // Only managers add people. Carol, added later, gets what the group already had.
    assert!(bob.add_to_group("Ops", carol_id).is_err());
    alice.add_to_group("Ops", carol_id).unwrap();
    carol.sync().unwrap();
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-2");
    assert_eq!(carol.open_item(pager).unwrap().1.password, "pager-pass");

    // Alice takes Bob out. His devices drop what the group gave him, and Alice's app gives
    // the group and then the folder new keys.
    let summary = alice.remove_from_group("Ops", bob_id).unwrap();
    assert_eq!(summary.rekeyed, 2, "{:?}", summary.rekey_problems);
    assert_eq!(alice.profile().groups[&group_id].generation, 2);
    assert_eq!(alice.profile().folders[&folder_id].generation, 1);
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());
    assert!(!bob.groups()[0].member);

    // Carol still opens everything: the login's copy for the group's first key through
    // the group's chain, and what's saved from now on with the new keys.
    carol.sync().unwrap();
    assert_eq!(carol.profile().groups[&group_id].generation, 2);
    assert_eq!(carol.open_item(pager).unwrap().1.password, "pager-pass");
    alice.edit(database, "db-3").unwrap();
    alice.edit(pager, "pager-2").unwrap();
    carol.sync().unwrap();
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-3");
    assert_eq!(carol.open_item(pager).unwrap().1.password, "pager-2");
    assert_eq!(alice.profile().items[&pager].keys.groups[0].generation, 2);

    // Carol joins the folder herself too. When the group stops having it, she keeps it,
    // and gets its key again as her own.
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    carol.sync().unwrap();
    assert!(carol.profile().folders[&folder_id].via_group.is_some());
    alice.remove_group_from_folder("Production", "Ops").unwrap();
    carol.sync().unwrap();
    assert!(carol.profile().folders[&folder_id].via_group.is_none());
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-3");

    // Carol leaves the group herself: the login shared with it goes, her folder stays.
    carol.remove_from_group("Ops", carol_id).unwrap();
    let names: Vec<String> = carol
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(names, ["Database"]);
    assert!(carol.profile().groups.is_empty());

    // Renaming and managers: Alice makes the group's new name stick for everyone.
    alice.rename_group("Ops", "Operations").unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.groups()[0].name, "Operations");
}

#[test]
fn passwords_to_change_after_someone_loses_access() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let alice_id = alice.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let names = |vault: &Vault| -> Vec<(String, String)> {
        vault
            .to_change()
            .unwrap()
            .into_iter()
            .map(|row| (row.name, row.user_name))
            .collect()
    };

    // Bob edits in Production and Carol views it; Bob also made a login of his own.
    alice.create_folder("Production").unwrap();
    for (name, password) in [("Database", "db-1"), ("Deploy key", "dk-1")] {
        let (overview, details) = login(name, password);
        alice.add(Some("Production"), overview, details).unwrap();
    }
    // One that signs in with Google has no password to change.
    let (mut overview, details) = login("Design tool", "");
    overview.sign_in = Some(keystead_core::items::SignIn {
        with: "google".into(),
        ..Default::default()
    });
    alice.add(Some("Production"), overview, details).unwrap();
    // Nor does one that's archived: its account is no longer in use.
    let (overview, details) = login("Old CRM", "crm-1");
    let crm = alice.add(Some("Production"), overview, details).unwrap();
    alice.archive(crm, "Account closed").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_identity.user_id, Role::View)
        .unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("VPN", "vpn-1");
    let vpn = bob.add(None, overview, details).unwrap();
    bob.share_item(vpn, alice_id, Role::Edit).unwrap();
    alice.sync().unwrap();
    assert!(names(&alice).is_empty());

    // Bob leaves Production: he could see both passwords. Alice can change them, so she
    // sees them, but not Design tool, which has none, nor Old CRM, archived; Carol only
    // views, so she doesn't.
    alice.remove_from_folder("Production", bob_id).unwrap();
    alice.sync().unwrap();
    let rows = alice.to_change().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.user_id == bob_id
        && row.folder.as_deref() == Some("Production")
        && row.since > 1_700_000_000));
    carol.sync().unwrap();
    assert!(names(&carol).is_empty());

    // Saving without a new password keeps it on the list; a new password takes it off.
    let database = alice.find_item("Database", None).unwrap();
    let (mut overview, details) = alice.open_item(database).unwrap();
    overview.username = "admin".into();
    alice.update(database, &overview, &details).unwrap();
    alice.sync().unwrap();
    assert_eq!(names(&alice).len(), 2);
    alice.edit(database, "db-2").unwrap();
    assert_eq!(names(&alice), [("Deploy key".into(), "Bob".into())]);
    alice.sync().unwrap();
    assert_eq!(names(&alice), [("Deploy key".into(), "Bob".into())]);

    // Dismissed, it's gone for good.
    let deploy_key = alice.find_item("Deploy key", None).unwrap();
    assert!(
        carol.dismiss(deploy_key, bob_id).is_err(),
        "viewers can't dismiss"
    );
    alice.dismiss(deploy_key, bob_id).unwrap();
    alice.sync().unwrap();
    assert!(names(&alice).is_empty());

    // Someone who gets access back isn't listed; removed from the team, they are again,
    // with what they made themselves.
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    alice.remove_from_folder("Production", bob_id).unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    alice.sync().unwrap();
    assert!(names(&alice).is_empty());
    alice.remove_user(bob_id).unwrap();
    let mut listed = names(&alice);
    listed.sort();
    assert_eq!(
        listed,
        [
            ("Database".into(), "Bob".into()),
            ("Deploy key".into(), "Bob".into()),
            ("VPN".into(), "Bob".into()),
        ]
    );

    // Deleting a login takes it off; the rest go in one step.
    alice.delete(vpn).unwrap();
    assert_eq!(names(&alice).len(), 2);
    assert_eq!(alice.dismiss_all(bob_id).unwrap(), 2);
    alice.sync().unwrap();
    assert!(names(&alice).is_empty());
}

#[test]
fn one_time_codes_are_kept_with_a_login_and_shared_with_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // A setup key as a site shows it: kept as a link, and the login becomes format 4.
    let (overview, mut details) = login("GitHub", "s3cret");
    details.otp = " jbsw y3dp ehpk 3pxp ".into();
    let github = alice.add(None, overview, details).unwrap();
    let saved = &alice.profile().items[&github];
    assert_eq!(saved.format, 4);
    let (overview, details) = alice.open_item(github).unwrap();
    assert!(overview.one_time_code);
    assert_eq!(details.otp, "otpauth://totp/?secret=JBSWY3DPEHPK3PXP");
    let code = alice.one_time_code(github).unwrap().unwrap();
    assert_eq!(code.code.len(), 6);
    assert!((1..=30).contains(&code.remaining));
    assert!(alice.list().unwrap()[0].has_one_time_code);

    // Whoever it's shared with gets the same codes; saving other changes keeps the code.
    alice.share_item(github, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    assert!(bob.list().unwrap()[0].has_one_time_code);
    assert!(bob.one_time_code(github).unwrap().is_some());
    bob.edit(github, "rotated").unwrap();
    alice.sync().unwrap();
    assert!(alice.one_time_code(github).unwrap().is_some());

    // Something that isn't a setup key is refused, without saving anything.
    let (overview, mut details) = alice.open_item(github).unwrap();
    details.otp = "not a key!".into();
    let error = alice.update(github, &overview, &details).unwrap_err();
    assert!(format!("{error:#}").contains("one-time code"), "{error:#}");

    // Removed, the login goes back to format 2 and has no codes.
    details.otp = String::new();
    alice.update(github, &overview, &details).unwrap();
    assert_eq!(alice.profile().items[&github].format, 2);
    assert!(alice.one_time_code(github).unwrap().is_none());
    assert!(!alice.list().unwrap()[0].has_one_time_code);
    assert_eq!(alice.too_new(), 0);
}

#[test]
fn custom_fields_are_kept_with_a_login_and_shared_with_it() {
    use keystead_core::items::CustomField;
    let field = |name: &str, value: &str| CustomField {
        name: name.into(),
        value: value.into(),
    };
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // Names are trimmed and an empty row is left out; the login becomes format 5.
    let (overview, mut details) = login("Bank", "s3cret");
    details.fields = vec![
        field(" PIN ", "4321"),
        field("", ""),
        field("Recovery code", "abcd-efgh"),
    ];
    let bank = alice.add(None, overview, details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 5);
    let (overview, mut details) = alice.open_item(bank).unwrap();
    assert_eq!(
        details.fields,
        vec![field("PIN", "4321"), field("Recovery code", "abcd-efgh")]
    );

    // Whoever it's shared with gets them; saving other changes keeps them.
    alice.share_item(bank, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.open_item(bank).unwrap().1.fields.len(), 2);
    bob.edit(bank, "rotated").unwrap();
    alice.sync().unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.fields.len(), 2);
    assert_eq!(alice.history(bank).unwrap()[0].changes, vec!["password"]);

    // A value without a name, or two fields with one name, is refused, without saving
    // anything, and the error doesn't repeat the name: it's decrypted data.
    details.fields = vec![field("", "orphan")];
    let error = alice.update(bank, &overview, &details).unwrap_err();
    assert!(format!("{error:#}").contains("needs a name"), "{error:#}");
    details.fields = vec![field("PIN", "1"), field("pin", "2")];
    let error = format!("{:#}", alice.update(bank, &overview, &details).unwrap_err());
    assert!(
        error.contains("same name") && !error.contains("PIN"),
        "{error}"
    );

    // Removed, the login goes back to format 2: no code, and no group copies.
    let (overview, mut details) = alice.open_item(bank).unwrap();
    details.fields.clear();
    alice.update(bank, &overview, &details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 2);
    assert!(alice.open_item(bank).unwrap().1.fields.is_empty());
    assert_eq!(
        alice.history(bank).unwrap()[0].changes,
        vec!["custom fields"]
    );
    assert_eq!(alice.too_new(), 0);
}

#[test]
fn custom_fields_can_be_shown_rather_than_hidden() {
    use keystead_core::items::{CustomField, split_fields};
    let field = |name: &str, value: &str| CustomField {
        name: name.into(),
        value: value.into(),
    };
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let row = |vault: &Vault, id| {
        let row = vault
            .list()
            .unwrap()
            .into_iter()
            .find(|row| row.id == id)
            .unwrap();
        (row.fields, row.shown_fields)
    };
    let expected = || {
        (
            vec![
                "PIN".to_owned(),
                "Account ID".into(),
                "Recovery code".into(),
            ],
            vec![("Account ID".to_owned(), "1234-5678".to_owned())],
        )
    };

    // Account ID shown, between two hidden ones: its value in the overview, listed in its
    // place, and only the hidden ones in the details. The login is format 8.
    let (mut overview, mut details) = login("Bank", "s3cret");
    (details.fields, overview.shown_fields) = split_fields([
        (field("PIN", "4321"), true),
        (field(" Account ID ", "1234-5678"), false),
        (field("Recovery code", "abcd"), true),
    ]);
    let bank = alice.add(None, overview, details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 8);
    assert_eq!(row(&alice, bank), expected());
    let (overview, details) = alice.open_item(bank).unwrap();
    assert_eq!(
        details.fields,
        vec![field("PIN", "4321"), field("Recovery code", "abcd")]
    );

    // Whoever it's shared with sees it the same, and saving other changes keeps it.
    alice.share_item(bank, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    assert_eq!(row(&bob, bank), expected());
    bob.edit(bank, "rotated").unwrap();
    alice.sync().unwrap();
    assert_eq!(row(&alice, bank), expected());

    // A shown and a hidden field of the same name are refused, and the error doesn't
    // repeat it: it's decrypted data.
    let (overview, mut details) = (overview, details.clone());
    details.fields.push(field("account id", "other"));
    let error = format!("{:#}", alice.update(bank, &overview, &details).unwrap_err());
    assert!(
        error.contains("same name") && !error.contains("ccount"),
        "{error}"
    );

    // Hidden again, it moves to the details, and History says the fields changed.
    let (mut overview, mut details) = alice.open_item(bank).unwrap();
    overview.shown_fields.clear();
    details.fields.insert(1, field("Account ID", "1234-5678"));
    alice.update(bank, &overview, &details).unwrap();
    assert_eq!(row(&alice, bank).1, vec![]);
    assert_eq!(alice.open_item(bank).unwrap().1.fields.len(), 3);
    assert_eq!(
        alice.history(bank).unwrap()[0].changes,
        vec!["custom fields"]
    );
}

/// A key that claims one public key and signs with another.
struct Mismatched(SoftwareDeviceKey, SoftwareDeviceKey);

impl DeviceSigner for Mismatched {
    fn public_key(&self) -> keystead_core::keys::DevicePublicKey {
        self.0.public()
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<keystead_core::encoding::Bytes> {
        Ok(self.1.sign(message))
    }
}

#[test]
fn a_device_gets_a_new_sign_in_key_its_account_signs() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);

    // A key that doesn't sign as it claims is refused before the server hears of it.
    let broken: Arc<dyn DeviceSigner> = Arc::new(Mismatched(
        SoftwareDeviceKey::generate(),
        SoftwareDeviceKey::generate(),
    ));
    assert!(alice.replace_device_key(broken).is_err());
    alice.sync().unwrap();

    let new_key: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    alice.replace_device_key(new_key.clone()).unwrap();
    alice.sync().unwrap();
    drop(alice);

    // Opened again: with the old key it can't sign in, with the new one it can.
    let path = fixture.profile("alice");
    let mut old = Vault::open(&path, &alice_secret, alice_signer).unwrap();
    assert!(old.sync().is_err());
    let mut new = Vault::open(&path, &alice_secret, new_key).unwrap();
    new.sync().unwrap();
}

#[test]
fn a_description_is_listed_searched_and_kept_in_format_5() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);

    let (mut overview, details) = login("Bank", "pw");
    overview.description = "  Online banking for the company account  ".into();
    let bank = alice.add(None, overview, details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 5);
    let rows = alice.list().unwrap();
    assert_eq!(
        rows[0].description,
        "Online banking for the company account"
    );

    // Cleared, the login goes back to format 2, and history says what changed.
    let (mut overview, details) = alice.open_item(bank).unwrap();
    overview.description.clear();
    alice.update(bank, &overview, &details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 2);
    assert_eq!(alice.history(bank).unwrap()[0].changes, vec!["description"]);
}

#[test]
fn several_logins_are_deleted_at_once_leaving_those_you_can_only_view() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;

    // Three of Alice's, one shared with Bob, and Bob's Wiki, which she can only view.
    let mut mine = Vec::new();
    for name in ["Bank", "Mail", "VPN"] {
        let (overview, details) = login(name, "pw");
        mine.push(alice.add(None, overview, details).unwrap());
    }
    alice.share_item(mine[1], bob_id, Role::Edit).unwrap();
    let (overview, details) = login("Wiki", "wiki-pw");
    let wiki = bob.add(None, overview, details).unwrap();
    bob.share_item(wiki, alice_id, Role::View).unwrap();
    alice.sync().unwrap();

    let mut chosen = mine.clone();
    chosen.push(wiki);
    let summary = alice.delete_many(&chosen).unwrap();
    assert_eq!(
        summary,
        keystead_client::DeletedMany {
            deleted: 3,
            changed_first: 0,
            view_only: 1
        }
    );
    let left: Vec<String> = alice
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(left, ["Wiki"]);
    assert_eq!(
        alice.deleted().unwrap().unwrap().len(),
        3,
        "kept for 30 days"
    );

    // For everyone who had them: Bob loses Mail, keeps his Wiki.
    bob.sync().unwrap();
    let left: Vec<String> = bob
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(left, ["Wiki"]);
}

#[test]
fn several_logins_are_archived_and_brought_back_at_once() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;

    // Five of Alice's, and Bob's Wiki, which she can only view.
    let mut mine = Vec::new();
    for name in ["A", "B", "C", "D", "E"] {
        let (overview, details) = login(name, "pw");
        mine.push(alice.add(None, overview, details).unwrap());
    }
    let (overview, details) = login("Wiki", "wiki-pw");
    let wiki = bob.add(None, overview, details).unwrap();
    bob.share_item(wiki, alice_id, Role::View).unwrap();
    alice.sync().unwrap();
    let mut chosen = mine.clone();
    chosen.push(wiki);

    let summary = alice.archive_many(&chosen, " Account closed ").unwrap();
    assert_eq!(
        summary,
        keystead_client::ArchivedMany {
            changed: 5,
            unchanged: 0,
            view_only: 1,
            changed_first: 0
        }
    );
    let rows = alice.list().unwrap();
    for id in &mine {
        let row = rows.iter().find(|row| row.id == *id).unwrap();
        assert!(row.archived_at.is_some());
        assert_eq!(row.archive_reason, "Account closed");
    }
    // The same again changes nothing.
    assert_eq!(
        alice
            .archive_many(&mine, "Account closed")
            .unwrap()
            .unchanged,
        5
    );

    // Back in use, all at once, for everyone; their passwords as they were.
    let summary = alice.unarchive_many(&chosen).unwrap();
    assert_eq!((summary.changed, summary.view_only), (5, 1));
    assert!(
        alice
            .list()
            .unwrap()
            .iter()
            .all(|row| row.archived_at.is_none())
    );
    assert_eq!(alice.open_item(mine[0]).unwrap().1.password, "pw");
    assert_eq!(alice.unarchive_many(&mine).unwrap().unchanged, 5);
}

#[test]
fn a_folder_is_archived_and_brought_back_as_a_whole() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let archived =
        |vault: &Vault| -> Vec<String> { vault.archived_folders().unwrap().into_iter().collect() };

    // Agency, shared with Bob, has Slack and Figma, and Billing in Retainers inside it.
    alice.create_folder("Agency").unwrap();
    alice.create_folder("Agency / Retainers").unwrap();
    alice.create_folder("Production").unwrap();
    let mut add = |folder: &str, name: &str| {
        let (overview, details) = login(name, "pw");
        alice.add(Some(folder), overview, details).unwrap()
    };
    let slack = add("Agency", "Slack");
    let figma = add("Agency", "Figma");
    let billing = add("Agency / Retainers", "Billing");
    add("Production", "Wiki");
    alice.share_folder("Agency", bob_id, Role::Edit).unwrap();

    // Archiving its logins one at a time, every one, leaves the folder in use.
    alice
        .archive_many(&[slack, figma, billing], "Account closed")
        .unwrap();
    assert!(archived(&alice).is_empty());
    alice.unarchive_many(&[figma, billing]).unwrap();

    // Archived as a whole, it's archived, with the folder inside it; Slack, archived on its
    // own, keeps why and doesn't say the folder.
    let summary = alice.archive_folder("Agency", " Contract ended ").unwrap();
    assert_eq!((summary.changed, summary.unchanged), (2, 1));
    assert_eq!(archived(&alice), ["Agency"]);
    let rows = alice.list().unwrap();
    let row = |id| rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row(figma).archive_reason, "Contract ended");
    assert_eq!(row(billing).archived_with.as_deref(), Some("Agency"));
    assert_eq!(row(slack).archive_reason, "Account closed");
    assert_eq!(row(slack).archived_with, None);
    // Bob sees it archived too, but can't archive or unarchive it: he can only edit it.
    bob.sync().unwrap();
    assert_eq!(archived(&bob), ["Agency"]);
    let error = bob.unarchive_folder("Agency").unwrap_err().to_string();
    assert!(error.contains("manage access"), "{error}");

    // A login added to it brings it back into use.
    let (overview, details) = login("Drive", "pw");
    let drive = bob.add(Some("Agency"), overview, details).unwrap();
    alice.sync().unwrap();
    assert!(archived(&alice).is_empty());
    bob.delete_many(&[drive]).unwrap();
    alice.sync().unwrap();
    assert_eq!(archived(&alice), ["Agency"]);

    // Unarchived, the logins archived with it come back; Slack stays archived.
    let summary = alice.unarchive_folder("Agency").unwrap();
    assert_eq!((summary.changed, summary.unchanged), (2, 1));
    assert!(archived(&alice).is_empty());
    let rows = alice.list().unwrap();
    let row = |id| rows.iter().find(|row| row.id == id).unwrap();
    assert!(row(figma).archived_at.is_none() && row(billing).archived_at.is_none());
    assert_eq!(row(slack).archive_reason, "Account closed");

    // With every login already archived on its own, archiving the folder makes them say it,
    // keeping when and why.
    alice
        .archive_many(&[figma, billing], "Account closed")
        .unwrap();
    let at = alice.list().unwrap()[0].archived_at;
    assert_eq!(alice.archive_folder("Agency", "").unwrap().changed, 3);
    assert_eq!(archived(&alice), ["Agency"]);
    let rows = alice.list().unwrap();
    assert!(
        rows.iter()
            .filter(|row| row.folder.as_deref() != Some("Production"))
            .all(|row| {
                row.archive_reason == "Account closed"
                    && row.archived_with.as_deref() == Some("Agency")
            })
    );
    assert_eq!(rows[0].archived_at, at);
    // An empty folder has nothing to archive.
    alice.create_folder("Empty").unwrap();
    assert!(alice.archive_folder("Empty", "").is_err());
}

#[test]
fn related_logins_link_both_ways() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // The VoIP line holds the phone number Bank sends its codes to.
    let (overview, details) = login("VoIP line", "voip-pw");
    let voip = alice.add(None, overview, details).unwrap();
    let (overview, details) = login("Bank", "bank-pw");
    let bank = alice.add(None, overview, details).unwrap();
    let related = |label: &str, login| Related {
        login,
        label: label.into(),
        unknown: Default::default(),
    };
    let (mut overview, details) = alice.open_item(bank).unwrap();
    overview.related = vec![related(" Phone number ", voip)];
    alice.update(bank, &overview, &details).unwrap();
    assert_eq!(alice.profile().items[&bank].format, 8);
    let rows = alice.list().unwrap();
    let row = rows.iter().find(|row| row.id == bank).unwrap();
    assert_eq!(
        row.related,
        [keystead_client::RelatedLink {
            login: voip,
            label: "Phone number".into()
        }]
    );
    let linked: Vec<(String, String)> = alice
        .linked_from(voip)
        .unwrap()
        .into_iter()
        .map(|(row, label)| (row.name, label))
        .collect();
    assert_eq!(linked, [("Bank".to_owned(), "Phone number".to_owned())]);
    // Archived, as an old account linked to what replaced it, it's still listed.
    alice.archive(bank, "Account closed").unwrap();
    let linked = alice.linked_from(voip).unwrap();
    assert_eq!(linked.len(), 1);
    assert!(linked[0].0.archived_at.is_some());
    alice.unarchive(bank).unwrap();
    let (overview, details) = alice.open_item(bank).unwrap();

    // Not to itself, nor to the same login twice, nor with a long label.
    let mut to_itself = overview.clone();
    to_itself.related.push(related("", bank));
    assert!(alice.update(bank, &to_itself, &details).is_err());
    let mut twice = overview.clone();
    twice.related.push(related("Again", voip));
    assert!(alice.update(bank, &twice, &details).is_err());
    let mut long = overview.clone();
    long.related[0].label = "x".repeat(41);
    assert!(alice.update(bank, &long, &details).is_err());

    // Shared without the VoIP line, Bob sees there's a related login, not what it is.
    alice.share_item(bank, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    let rows = bob.list().unwrap();
    let row = rows.iter().find(|row| row.id == bank).unwrap();
    assert_eq!(row.related.len(), 1);
    assert!(rows.iter().all(|row| row.id != voip));

    // Its history says what changed, under the share that came after.
    let history = alice.history(bank).unwrap();
    assert!(
        history[0].changes.is_empty(),
        "sharing changes only who has it"
    );
    assert!(
        history
            .iter()
            .any(|entry| entry.changes == ["related logins"])
    );
}

#[test]
fn several_logins_are_shared_at_once_leaving_those_you_dont_manage() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();

    // Three of Alice's, Mail already shared with Bob, and Bob's Wiki, which she can only view.
    let mut mine = Vec::new();
    for name in ["Bank", "Mail", "VPN"] {
        let (overview, details) = login(name, "pw");
        mine.push(alice.add(None, overview, details).unwrap());
    }
    alice.share_item(mine[1], bob_id, Role::Edit).unwrap();
    let (overview, details) = login("Wiki", "wiki-pw");
    let wiki = bob.add(None, overview, details).unwrap();
    bob.share_item(wiki, alice_id, Role::View).unwrap();
    alice.sync().unwrap();

    let mut chosen = mine.clone();
    chosen.push(wiki);
    let mut reports = Vec::new();
    let summary = alice
        .share_many_reporting(
            &chosen,
            ShareWith::User(bob_id),
            Role::Edit,
            &mut |done, total| {
                reports.push((done, total));
            },
        )
        .unwrap();
    assert_eq!(
        summary,
        SharedMany {
            shared: 2,
            not_managed: 1,
            already: 1,
            changed_first: 0
        }
    );
    // In batches, as one request each.
    assert_eq!(reports, [(0, 2), (2, 2)]);
    bob.sync().unwrap();
    let rows = bob.list().unwrap();
    for id in &mine {
        let row = rows.iter().find(|row| row.id == *id).unwrap();
        assert_eq!(row.role, Role::Edit, "{}", row.name);
    }

    // With a group: everyone in it gets them, the one she can only view stays as it is.
    alice.create_group("Ops", &[carol_id]).unwrap();
    let summary = alice
        .share_many_reporting(&chosen, ShareWith::Group("Ops"), Role::View, &mut |_, _| {})
        .unwrap();
    assert_eq!((summary.shared, summary.not_managed), (3, 1));
    carol.sync().unwrap();
    let names: Vec<String> = carol
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(names, ["Bank", "Mail", "VPN"]);
}

/// Logins shared at once are saved in batches, each with its signed entry, and one someone
/// saved meanwhile, which the server refuses the batch for, is shared on top of theirs.
#[test]
fn logins_shared_at_once_are_signed_and_keep_changes_made_meanwhile() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let password = |vault: &Vault, item| vault.open_item(item).unwrap().1.password.clone();

    let mut mine = Vec::new();
    for name in ["Bank", "Mail", "VPN"] {
        let (overview, details) = login(name, "first");
        mine.push(alice.add(None, overview, details).unwrap());
    }
    // Carol may change VPN, and does, after Alice's last sync.
    alice
        .share_item(mine[2], carol_identity.user_id, Role::Edit)
        .unwrap();
    carol.sync().unwrap();
    alice.sync().unwrap();
    carol.edit(mine[2], "carols").unwrap();

    let summary = alice
        .share_many_reporting(&mine, ShareWith::User(bob_id), Role::Edit, &mut |_, _| {})
        .unwrap();
    assert_eq!((summary.shared, summary.changed_first), (3, 0));
    let entries = |id| alice.profile().item_entries.get(&id).map_or(0, Vec::len);
    assert_eq!(
        [entries(mine[0]), entries(mine[1]), entries(mine[2])],
        [1, 1, 2]
    );
    assert_eq!(password(&alice, mine[2]), "carols");

    // Bob, made an editor by those entries, changes each, and Alice's app takes them.
    bob.sync().unwrap();
    for &id in &mine {
        bob.edit(id, "bobs").unwrap();
    }
    assert_eq!(alice.sync().unwrap().rejected, 0);
    assert!(mine.iter().all(|&id| password(&alice, id) == "bobs"));

    // With nothing changed meanwhile, they go in one request, each signed.
    let mut more = Vec::new();
    for name in ["Wiki", "Git"] {
        let (overview, details) = login(name, "first");
        more.push(alice.add(None, overview, details).unwrap());
    }
    let single_saves = fixture.single_saves.load(Ordering::Relaxed);
    let summary = alice
        .share_many_reporting(&more, ShareWith::User(bob_id), Role::Edit, &mut |_, _| {})
        .unwrap();
    assert_eq!(summary.shared, 2);
    assert_eq!(fixture.single_saves.load(Ordering::Relaxed), single_saves);
    let entries = |id| alice.profile().item_entries.get(&id).map_or(0, Vec::len);
    assert_eq!([entries(more[0]), entries(more[1])], [1, 1]);
    bob.sync().unwrap();
    bob.edit(more[0], "bobs").unwrap();
    assert_eq!(alice.sync().unwrap().rejected, 0);
    assert_eq!(password(&alice, more[0]), "bobs");
}

#[test]
fn a_logins_history_shows_what_changed_and_brings_back_old_versions() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let changes = |rows: &[keystead_client::HistoryRow]| -> Vec<(u64, Vec<String>)> {
        rows.iter()
            .map(|row| (row.version, row.changes.clone()))
            .collect()
    };

    // Created, then a new password, then new notes.
    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();
    alice.edit(bank, "second").unwrap();
    let (overview, mut details) = alice.open_item(bank).unwrap();
    details.notes = "PIN in the safe".into();
    alice.update(bank, &overview, &details).unwrap();
    let rows = alice.history(bank).unwrap();
    assert_eq!(
        changes(&rows),
        [
            (3, vec!["notes".to_owned()]),
            (2, vec!["password".to_owned()]),
            (1, vec!["created".to_owned()]),
        ]
    );
    assert!(rows[0].current && !rows[1].current);
    assert!(
        rows.iter()
            .all(|row| row.readable && row.saved_at.is_some() && row.author == "Alice")
    );
    assert_eq!(alice.history_version(bank, 1).unwrap().1.password, "first");

    // Bringing back version 1 is a new version with its password and notes.
    alice.restore(bank, 1).unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.password, "first");
    let rows = alice.history(bank).unwrap();
    assert_eq!(rows[0].version, 4);
    assert_eq!(rows[0].changes, ["password", "notes"]);
    assert!(alice.restore(bank, 4).is_err(), "already current");

    // Viewers can't see the history; an editor added later can't open versions from
    // before it was shared with them.
    alice.share_item(bank, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    let error = bob.history(bank).unwrap_err();
    assert!(format!("{error:#}").contains("edit"), "{error:#}");
    alice.set_item_role(bank, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    let rows = bob.history(bank).unwrap();
    assert!(rows[0].readable);
    assert!(!rows.iter().find(|row| row.version == 1).unwrap().readable);

    // The server keeps ten earlier versions; deleting the login deletes them.
    for n in 0..12 {
        alice.edit(bank, &format!("p{n}")).unwrap();
    }
    assert_eq!(alice.history(bank).unwrap().len(), 11);
    alice.delete(bank).unwrap();
    assert!(alice.history(bank).is_err());
}

#[test]
fn a_new_device_joins_from_one_the_account_already_has() {
    use keystead_client::{DeviceSetupLine, JoiningDevice};

    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let (overview, details) = login("Bank", "s3cret");
    let bank = alice.add(None, overview, details).unwrap();

    // Alice's Mac starts; the line goes to her new laptop, which joins and shows a code.
    let line = alice.start_adding_device().unwrap();
    assert_eq!(alice.new_device().unwrap(), None);
    let joining =
        JoiningDevice::start(DeviceSetupLine::parse(&line.command()).unwrap(), "Laptop").unwrap();
    assert!(joining.poll().unwrap().is_none(), "nothing sent yet");
    // The line works once.
    assert!(JoiningDevice::start(line.clone(), "Someone else").is_err());
    assert_eq!(alice.new_device().unwrap().as_deref(), Some("Laptop"));

    // A wrong code, or another account's secret, sends nothing.
    let error = alice
        .send_account_to_new_device("0000-0000-0000-0000-0000", &alice_secret)
        .unwrap_err();
    assert!(format!("{error:#}").contains("isn't the code"), "{error:#}");
    assert!(
        alice
            .send_account_to_new_device(joining.code(), &bob_secret)
            .is_err()
    );
    // Typed with spaces and in capitals, it still matches.
    let typed = joining.code().to_uppercase().replace('-', " ");
    assert_eq!(
        alice
            .send_account_to_new_device(&typed, &alice_secret)
            .unwrap(),
        "Laptop"
    );

    // The laptop gets the secret and registers itself as recovery does.
    let secret = joining.poll().unwrap().expect("sent");
    let mut laptop = joining
        .finish(
            &fixture.profile("alice-laptop"),
            NewAccount {
                server: &joining.line().server,
                secret: &secret,
                device_id: DeviceId::random(),
                device_name: "Laptop",
                signer: Arc::new(SoftwareDeviceKey::generate()),
            },
        )
        .unwrap();
    assert_eq!(laptop.whoami().user_id, alice.whoami().user_id);
    laptop.sync().unwrap();
    assert_eq!(laptop.open_item(bank).unwrap().1.password, "s3cret");
    assert_eq!(alice.devices().unwrap().len(), 2);
    // It's done: the transfer is gone.
    assert!(joining.poll().is_err());
}

/// Adds a device to `from`'s account the way Add a Device does: a line, the new device's
/// code typed back, then the new device registering itself.
fn add_device_from(
    fixture: &Fixture,
    from: &mut Vault,
    secret: &AccountSecret,
    name: &str,
) -> Vault {
    use keystead_client::{DeviceSetupLine, JoiningDevice};
    let line = from.start_adding_device().unwrap();
    let joining =
        JoiningDevice::start(DeviceSetupLine::parse(&line.command()).unwrap(), name).unwrap();
    from.new_device().unwrap();
    from.send_account_to_new_device(joining.code(), secret)
        .unwrap();
    let sent = joining.poll().unwrap().expect("sent");
    joining
        .finish(
            &fixture.profile(name),
            NewAccount {
                server: &joining.line().server,
                secret: &sent,
                device_id: DeviceId::random(),
                device_name: name,
                signer: Arc::new(SoftwareDeviceKey::generate()),
            },
        )
        .unwrap()
}

/// A new device for `secret`'s account, from its Recovery Kit.
fn from_kit(
    fixture: &Fixture,
    name: &str,
    secret: &AccountSecret,
    owner: Option<&str>,
) -> anyhow::Result<Vault> {
    recover(
        &fixture.profile(name),
        NewAccount {
            server: &fixture.url,
            secret,
            device_id: DeviceId::random(),
            device_name: name,
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        owner,
    )
}

#[test]
fn a_member_changes_their_kit_and_keeps_what_they_had() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("Bob's bank", "b4nk");
    let bank = bob.add(None, overview, details).unwrap();
    // A login Bob saved with his old keys, which Carol must still take as his.
    let aws = bob
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.name == "AWS root")
        .unwrap()
        .id;
    bob.edit(aws, "rotated").unwrap();
    let mut laptop = add_device_from(&fixture, &mut bob, &bob_secret, "Laptop");

    let new_secret = AccountSecret::generate();
    let started = bob.start_kit_change(&new_secret).unwrap();
    assert!(!started.owner);
    // From now on the old kit adds no device, and the account adds none from another.
    let Err(error) = from_kit(&fixture, "Thief", &bob_secret, None) else {
        panic!("the old kit added a device");
    };
    assert!(format!("{error:#}").contains("being replaced"), "{error:#}");
    assert!(bob.start_adding_device().is_err());
    // Bob's other device sees it, to cancel it if it wasn't him.
    laptop.sync().unwrap();
    let waiting = laptop.kit_change().unwrap();
    assert!(!waiting.here && !waiting.owner);
    assert_eq!(waiting.fingerprint, started.fingerprint);
    // Until it's done, only the device that started it makes changes for Bob: nothing a
    // device added with his old kit signs meanwhile makes the owner's list.
    let (overview, details) = login("Sneaky", "x");
    let error = laptop.add(None, overview, details).unwrap_err();
    assert!(format!("{error:#}").contains("being changed"), "{error:#}");
    bob.sync().unwrap();
    assert!(bob.kit_change().unwrap().here);

    // The owner sees it, and approves it after hearing the fingerprint.
    let row = alice
        .users()
        .unwrap()
        .into_iter()
        .find(|row| row.user_id == bob_id)
        .unwrap();
    assert!(row.recovering && row.kit_change);
    assert!(alice.approve_recovery(bob_id, "0000 0000").is_err());
    alice
        .approve_recovery(bob_id, &started.fingerprint)
        .unwrap();

    // Bob's device moves to the new keys, and has everything it had.
    let summary = bob.sync().unwrap();
    assert!(summary.kit_changed, "{:?}", summary.rekey_problems);
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    assert_eq!(bob.whoami().fingerprint, started.fingerprint);
    assert!(bob.kit_change().is_none());
    bob.sync().unwrap();
    assert_eq!(bob.open_item(bank).unwrap().1.password, "b4nk");
    assert_eq!(bob.open_item(aws).unwrap().1.password, "rotated");
    // The device that asked carries on; the others are signed out.
    assert!(laptop.sync().is_err());

    // What Alice saves from now on, Bob opens with his new keys.
    alice.sync().unwrap();
    let (overview, details) = login("GitHub", "gh-pass");
    let github = alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.open_item(github).unwrap().1.password, "gh-pass");
    // Carol trusts his new keys, and what his old ones had signed.
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rejected, 0);
    assert_eq!(carol.open_item(aws).unwrap().1.password, "rotated");
    assert!(
        carol
            .users()
            .unwrap()
            .iter()
            .any(|row| row.user_id == bob_id && row.approved)
    );

    // The old kit opens nothing; the new one adds a device.
    let owner = alice.whoami().fingerprint;
    assert!(from_kit(&fixture, "Old kit", &bob_secret, Some(&owner)).is_err());
    let mut phone = from_kit(&fixture, "Phone", &new_secret, Some(&owner)).unwrap();
    phone.sync().unwrap();
    assert_eq!(phone.open_item(bank).unwrap().1.password, "b4nk");
}

#[test]
fn a_change_of_a_kit_cancelled_on_another_device_ends_and_the_old_kit_works_again() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let mut laptop = add_device_from(&fixture, &mut bob, &bob_secret, "Laptop");
    let before = bob.whoami().fingerprint;
    bob.start_kit_change(&AccountSecret::generate()).unwrap();
    laptop.sync().unwrap();
    laptop.cancel_kit_change().unwrap();
    let summary = bob.sync().unwrap();
    assert!(summary.kit_change_ended && !summary.kit_changed);
    assert_eq!(bob.whoami().fingerprint, before);
    // The device it was started on says so; the one that cancelled it knows.
    let ended = bob.kit_change_ended().unwrap();
    assert!(ended.here && ended.why == KitChangeEnd::Cancelled);
    laptop.sync().unwrap();
    assert!(laptop.kit_change_ended().is_none());
    let row = alice
        .users()
        .unwrap()
        .into_iter()
        .find(|row| row.user_id == bob_id)
        .unwrap();
    assert!(!row.recovering);
    from_kit(
        &fixture,
        "Phone",
        &bob_secret,
        Some(&alice.whoami().fingerprint),
    )
    .unwrap();
}

/// Signing out of the device that started a change, or removing it, ends the change: the
/// new kit, which the person may have saved already, never opens anything. The account's
/// other devices say so.
#[test]
fn a_change_of_a_kit_whose_device_goes_is_told_to_the_others() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let mut desktop = add_device_from(&fixture, &mut alice, &alice_secret, "Desktop");
    let new_secret = AccountSecret::generate();
    desktop.start_kit_change(&new_secret).unwrap();
    assert!(alice.sync().unwrap().changed);
    let waiting = alice.kit_change().unwrap();
    assert!(!waiting.here && waiting.device_name == "Desktop");
    // It says so before the first sync of its next run, too.
    let mut alice = Vault::open(&fixture.profile("alice"), &alice_secret, alice_signer).unwrap();
    assert_eq!(alice.kit_change(), Some(waiting));

    desktop.sign_out().unwrap();
    assert!(alice.sync().unwrap().changed);
    assert!(alice.kit_change().is_none());
    let ended = alice.kit_change_ended().unwrap();
    assert_eq!(ended.device_name, "Desktop");
    assert!(!ended.here && ended.why == KitChangeEnd::DeviceGone);
    // The new kit opens nothing, and the one from before works.
    let Err(error) = from_kit(&fixture, "Phone", &new_secret, None) else {
        panic!("the kit of a change that ended added a device");
    };
    assert!(
        error.to_string().starts_with("no account on this server"),
        "{error:#}"
    );
    let mut phone = from_kit(&fixture, "Phone", &alice_secret, None).unwrap();
    phone.sync().unwrap();
    assert!(phone.kit_change_ended().is_none());
    // Said until it's dismissed.
    alice.sync().unwrap();
    assert!(alice.kit_change_ended().is_some());
    alice.dismiss_kit_change_ended().unwrap();
    alice.sync().unwrap();
    assert!(alice.kit_change_ended().is_none());

    // Removing the device ends it too: the one that removed it was told before, and only
    // the others say so.
    phone.start_kit_change(&AccountSecret::generate()).unwrap();
    let mut tablet = {
        // Added while no change waits.
        alice.cancel_kit_change().unwrap();
        from_kit(&fixture, "Tablet", &alice_secret, None).unwrap()
    };
    phone.start_kit_change(&AccountSecret::generate()).unwrap();
    alice.sync().unwrap();
    tablet.sync().unwrap();
    let from = alice.kit_change().unwrap().device_id;
    alice.remove_device(from).unwrap();
    assert!(alice.kit_change().is_none());
    alice.sync().unwrap();
    assert!(alice.kit_change_ended().is_none());
    tablet.sync().unwrap();
    assert_eq!(
        tablet.kit_change_ended().unwrap().why,
        KitChangeEnd::DeviceGone
    );
    // Another change waiting takes the notice's place.
    alice.start_kit_change(&AccountSecret::generate()).unwrap();
    tablet.sync().unwrap();
    assert!(tablet.kit_change().is_some() && tablet.kit_change_ended().is_none());
}

/// When the server's answer to starting a change is lost, the change may wait there or not:
/// this device keeps the new kit, the only copy if it does, and the next sync says which,
/// also after a restart.
#[test]
fn a_change_of_a_kit_whose_start_went_unanswered_is_settled_by_the_next_sync() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        bob_secret,
        bob_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let reopen = |new: &AccountSecret| {
        let mut bob =
            Vault::open(&fixture.profile("bob"), &bob_secret, bob_signer.clone()).unwrap();
        bob.resume_kit_change(new);
        bob
    };

    // The server has it: it waits, and goes on as any change does.
    for restart in [false, true] {
        let new_secret = AccountSecret::generate();
        fixture.lose_answer("/v1/key-change");
        let started = bob.start_kit_change(&new_secret).unwrap();
        assert!(started.unanswered.unwrap().contains("504"));
        assert!(bob.kit_change().is_none() && bob.kit_change_ended().is_none());
        if restart {
            drop(bob);
            bob = reopen(&new_secret);
        }
        assert!(!bob.sync().unwrap().kit_change_ended);
        let waiting = bob.kit_change().unwrap();
        assert!(waiting.here && waiting.fingerprint == started.fingerprint);
        assert!(bob.kit_change_ended().is_none());
        if restart {
            alice
                .approve_recovery(bob_id, &started.fingerprint)
                .unwrap();
            assert!(bob.sync().unwrap().kit_changed);
            assert_eq!(bob.whoami().fingerprint, started.fingerprint);
        } else {
            bob.cancel_kit_change().unwrap();
        }
    }

    // The server never had it: said so here, and the kit from before is Alice's still.
    let fingerprint = alice.whoami().fingerprint;
    fixture.lose_request("/v1/owner/key-change");
    let started = alice.start_kit_change(&AccountSecret::generate()).unwrap();
    assert!(started.unanswered.unwrap().contains("502"));
    let summary = alice.sync().unwrap();
    assert!(summary.kit_change_ended && !summary.kit_changed && summary.changed);
    let ended = alice.kit_change_ended().unwrap();
    assert!(ended.here && ended.owner && ended.why == KitChangeEnd::NotStarted);
    assert_eq!(alice.whoami().fingerprint, fingerprint);
    // Another start works, and a cancelled one is said to be cancelled again.
    let mut desktop = from_kit(&fixture, "Desktop", &alice_secret, None).unwrap();
    assert!(
        alice
            .start_kit_change(&AccountSecret::generate())
            .unwrap()
            .unanswered
            .is_none()
    );
    desktop.cancel_kit_change().unwrap();
    assert!(alice.sync().unwrap().kit_change_ended);
    assert_eq!(
        alice.kit_change_ended().unwrap().why,
        KitChangeEnd::Cancelled
    );
}

/// The owner's change lapses if the device it was started on isn't there to finish it: that
/// device drops the new kit when it's back, and each of the owner's devices says why.
#[test]
fn an_owners_change_nobody_finished_lapses() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        ..
    } = team(&fixture);
    let mut desktop = add_device_from(&fixture, &mut alice, &alice_secret, "Desktop");
    // Three days, as on a real server, and none of them gone yet.
    let now = "CAST(strftime('%s', 'now') AS INTEGER)";
    let new_secret = AccountSecret::generate();
    desktop.start_kit_change(&new_secret).unwrap();
    fixture.lie(&format!(
        "UPDATE owner_changes SET finishes_at = {now} + 259200"
    ));
    assert!(!desktop.sync().unwrap().kit_change_ended);
    alice.sync().unwrap();
    for vault in [&alice, &desktop] {
        let waiting = vault.kit_change().unwrap();
        assert_eq!(waiting.lapses_at, Some(waiting.until + 7 * 24 * 60 * 60));
    }

    // Both last synced just before it lapsed, when the desktop couldn't finish it, as Bob's
    // device was too old to follow.
    fixture.lie(&format!(
        "UPDATE owner_changes SET finishes_at = {now} - 604800 + 4"
    ));
    fixture.lie("UPDATE devices SET app_version = '0.39.0' WHERE user_id = 2");
    let summary = desktop.sync().unwrap();
    assert!(!summary.kit_changed && !summary.kit_change_ended);
    assert_eq!(summary.rekey_problems.len(), 1);
    alice.sync().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(5));

    let summary = desktop.sync().unwrap();
    assert!(summary.kit_change_ended && !summary.kit_changed);
    alice.sync().unwrap();
    for (vault, here) in [(&alice, false), (&desktop, true)] {
        assert!(vault.kit_change().is_none());
        let ended = vault.kit_change_ended().unwrap();
        assert!(ended.owner && ended.here == here);
        assert_eq!(ended.why, KitChangeEnd::Lapsed);
        assert_eq!(ended.device_name, "Desktop");
    }
    // The kit from before is the owner's, and the new one nobody's.
    let mut phone = from_kit(&fixture, "Phone", &alice_secret, None).unwrap();
    phone.sync().unwrap();
    assert!(from_kit(&fixture, "Thief", &new_secret, None).is_err());
}

/// A kit is checked before anything is set up with it, and says why it opens nothing.
#[test]
fn a_kit_is_checked_before_setting_up_with_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let owner = alice.whoami().fingerprint;
    let check = |secret: &AccountSecret, owner: Option<&str>| {
        check_recovery_kit(&fixture.url, secret, owner)
            .map(|kit| kit.owner)
            .map_err(|error| format!("{error:#}"))
    };
    assert_eq!(check(&alice_secret, None), Ok(true));
    assert_eq!(check(&alice_secret, Some(&owner)), Ok(true));
    assert_eq!(check(&bob_secret, Some(&owner)), Ok(false));
    // A member who leaves the owner's fingerprint out, or mistypes it, hears so.
    assert!(check(&bob_secret, None).is_err());
    assert!(check(&bob_secret, Some("0000-0000")).is_err());
    let refusal = check(&AccountSecret::generate(), None).unwrap_err();
    assert!(
        refusal.starts_with("no account on this server"),
        "{refusal}"
    );

    let new_secret = AccountSecret::generate();
    let started = bob.start_kit_change(&new_secret).unwrap();
    let refusal = check(&bob_secret, Some(&owner)).unwrap_err();
    assert!(refusal.contains("being replaced"), "{refusal}");
    let refusal = check(&new_secret, Some(&owner)).unwrap_err();
    assert!(refusal.contains("owner approves it"), "{refusal}");
    alice
        .approve_recovery(bob.whoami().user_id, &started.fingerprint)
        .unwrap();
    assert!(bob.sync().unwrap().kit_changed);
    assert!(bob.kit_change_ended().is_none());
    let refusal = check(&bob_secret, Some(&owner)).unwrap_err();
    assert!(refusal.contains("replaced by a newer one"), "{refusal}");
    assert_eq!(check(&new_secret, Some(&owner)), Ok(false));

    // The owner's, once done: the new kit with either fingerprint, as apps follow the
    // owner's keys from the old one.
    let next = AccountSecret::generate();
    let started = alice.start_kit_change(&next).unwrap();
    let refusal = check(&next, None).unwrap_err();
    assert!(refusal.contains("hasn't taken effect yet"), "{refusal}");
    assert!(alice.sync().unwrap().kit_changed);
    assert!(alice.kit_change_ended().is_none());
    assert_eq!(check(&next, Some(&started.fingerprint)), Ok(true));
    assert_eq!(check(&next, Some(&owner)), Ok(true));
    let refusal = check(&alice_secret, None).unwrap_err();
    assert!(refusal.contains("replaced by a newer one"), "{refusal}");
    // Checking registered nothing.
    assert_eq!(bob.devices().unwrap().len(), 1);
    assert_eq!(alice.devices().unwrap().len(), 1);
}

#[test]
fn a_change_of_a_kit_done_while_the_server_is_away_keeps_everything_for_later() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    // A folder only Bob is in, which nobody else could give him back.
    bob.sync().unwrap();
    bob.create_folder("Bob's").unwrap();
    let (overview, details) = login("Private", "pr1vate");
    let private = bob.add(Some("Bob's"), overview, details).unwrap();
    let started = bob.start_kit_change(&AccountSecret::generate()).unwrap();
    alice
        .approve_recovery(bob_id, &started.fingerprint)
        .unwrap();
    // The change is done, but giving the folder to the new keys fails for now.
    fixture.restores_fail.store(true, Ordering::Relaxed);
    let summary = bob.sync().unwrap();
    assert!(summary.kit_changed);
    assert!(!summary.rekey_problems.is_empty());
    // Back: the next sync gives it, from the copy kept for the new keys.
    fixture.restores_fail.store(false, Ordering::Relaxed);
    bob.sync().unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.open_item(private).unwrap().1.password, "pr1vate");
}

#[test]
fn a_recovery_the_owner_starts_after_a_change_of_kit_is_an_ordinary_one() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let owner = alice.whoami().fingerprint;
    let recover_bob = |alice: &mut Vault, name: &str| {
        let line = alice.start_recovery(bob_id, false).unwrap();
        let secret = AccountSecret::generate();
        let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
        let device_id = DeviceId::random();
        let claim = claim_recovery(
            &line,
            &new_device(&fixture, &secret, device_id, signer.clone()),
        )
        .unwrap();
        let request = alice.recovery_request(bob_id).unwrap().unwrap();
        assert!(request.claimed && !request.kit_change);
        alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
        let mut recovered = keystead_client::finish_recovery(
            &fixture.profile(name),
            new_device(&fixture, &secret, device_id, signer),
            &line,
        )
        .unwrap();
        recovered.sync().unwrap();
        (recovered, secret)
    };

    // Bob's change waits; the owner starts a recovery for him instead, which replaces it.
    bob.start_kit_change(&AccountSecret::generate()).unwrap();
    let line = alice.start_recovery(bob_id, false).unwrap();
    let summary = bob.sync().unwrap();
    assert!(summary.kit_change_ended);
    assert!(bob.kit_change().is_none());
    alice.cancel_recovery(bob_id).unwrap();
    drop(line);
    let (mut bob, bob_secret) = recover_bob(&mut alice, "Bob 2");
    // His kit works as ever.
    from_kit(&fixture, "Bob 3", &bob_secret, Some(&owner)).unwrap();

    // After a change approved, a recovery is an ordinary one too.
    let started = bob.start_kit_change(&AccountSecret::generate()).unwrap();
    alice
        .approve_recovery(bob_id, &started.fingerprint)
        .unwrap();
    assert!(bob.sync().unwrap().kit_changed);
    let (mut again, _) = recover_bob(&mut alice, "Bob 4");
    assert!(again.sync().unwrap().rekey_problems.is_empty());
}

#[test]
fn the_owner_changes_their_kit_and_everyone_follows() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    let old_fingerprint = alice.whoami().fingerprint;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    let (overview, details) = login("Alice's bank", "4lice");
    let bank = alice.add(None, overview, details).unwrap();
    bob.set_escrow(true).unwrap();
    let (overview, details) = login("Bob's bank", "b4nk");
    let bobs_bank = bob.add(None, overview, details).unwrap();
    let mut desktop = add_device_from(&fixture, &mut alice, &alice_secret, "Desktop");
    alice.invite("Dave").unwrap();
    bob.sync().unwrap();
    carol.sync().unwrap();

    let new_secret = AccountSecret::generate();
    let started = alice.start_kit_change(&new_secret).unwrap();
    assert!(started.owner);
    // While it waits, the old kit adds no device, and only the device that started it
    // makes changes as the owner; the others can still see it, and cancel it.
    assert!(from_kit(&fixture, "Thief", &alice_secret, None).is_err());
    desktop.sync().unwrap();
    let waiting = desktop.kit_change().unwrap();
    assert!(waiting.owner && !waiting.here);
    let (overview, details) = login("Sneaky", "x");
    let error = desktop.add(None, overview, details).unwrap_err();
    assert!(format!("{error:#}").contains("being changed"), "{error:#}");

    // The wait is over (none here): the next sync on the device that started it finishes.
    let summary = alice.sync().unwrap();
    assert!(summary.kit_changed, "{:?}", summary.rekey_problems);
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    assert_eq!(summary.revoked_invites, ["Dave"]);
    assert_eq!(alice.whoami().fingerprint, started.fingerprint);
    alice.sync().unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.password, "4lice");
    assert_eq!(alice.open_item(aws).unwrap().1.password, "s3cret");
    assert!(desktop.sync().is_err());

    // Members follow the hand-over, say so once, and keep trusting everyone and what the
    // old keys had signed.
    let summary = bob.sync().unwrap();
    assert_eq!(summary.rejected, 0);
    let notice = bob.owner_change_notice().unwrap();
    assert_eq!(notice.fingerprint, started.fingerprint);
    assert_eq!(bob.whoami().owner_fingerprint, started.fingerprint);
    assert_eq!(bob.open_item(aws).unwrap().1.password, "s3cret");
    bob.dismiss_owner_change_notice().unwrap();
    assert!(bob.owner_change_notice().is_none());
    assert!(carol.users().unwrap().iter().all(|row| row.approved));
    // The owner's new keys sign what comes next.
    alice.sync().unwrap();
    let (overview, details) = login("GitHub", "gh-pass");
    let github = alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.open_item(github).unwrap().1.password, "gh-pass");

    // Kits and lines made before name the old fingerprint, and still work.
    let mut phone = from_kit(&fixture, "Phone", &bob_secret, Some(&old_fingerprint)).unwrap();
    assert_eq!(phone.sync().unwrap().rejected, 0);
    assert_eq!(phone.open_item(aws).unwrap().1.password, "s3cret");
    // The owner's old kit opens nothing; the new one is the owner's.
    assert!(from_kit(&fixture, "Old", &alice_secret, None).is_err());
    let mut laptop = from_kit(&fixture, "Laptop", &new_secret, None).unwrap();
    laptop.sync().unwrap();
    assert_eq!(laptop.open_item(bank).unwrap().1.password, "4lice");
    // Bob's personal key in escrow is the new keys' to open: when he loses everything,
    // his own logins come back.
    let line = alice.start_recovery(bob_id, true).unwrap();
    assert_eq!(line.owner_fingerprint, started.fingerprint);
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let device_id = DeviceId::random();
    let claim = claim_recovery(
        &line,
        &new_device(&fixture, &secret, device_id, signer.clone()),
    )
    .unwrap();
    assert!(alice.recovery_request(bob_id).unwrap().unwrap().escrow);
    let approved = alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
    assert!(approved.own_logins);
    let mut new_bob = keystead_client::finish_recovery(
        &fixture.profile("new-bob"),
        new_device(&fixture, &secret, device_id, signer),
        &line,
    )
    .unwrap();
    new_bob.sync().unwrap();
    new_bob.sync().unwrap();
    assert_eq!(new_bob.open_item(bobs_bank).unwrap().1.password, "b4nk");
}

#[test]
fn any_of_an_accounts_devices_renames_them() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        ..
    } = team(&fixture);
    let mut laptop = add_device_from(&fixture, &mut alice, &alice_secret, "Laptop");
    let id_of = |vault: &mut Vault| {
        vault
            .devices()
            .unwrap()
            .into_iter()
            .find(|device| device.current)
            .unwrap()
            .id
    };
    let names = |vault: &mut Vault| {
        let mut names: Vec<_> = vault
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        names.sort();
        names
    };
    let (alice_id, laptop_id) = (id_of(&mut alice), id_of(&mut laptop));

    // Another device, kept without what would disguise it; then the device itself.
    let renamed = alice
        .rename_device(laptop_id, " Work \u{202E}potpaL\u{202C} ")
        .unwrap();
    assert_eq!(renamed, "Work potpaL");
    laptop.rename_device(laptop_id, "Work Laptop").unwrap();
    alice.rename_device(alice_id, "Studio Mac").unwrap();
    assert_eq!(names(&mut laptop), ["Studio Mac", "Work Laptop"]);

    // No name, or someone else's device: refused, saying why.
    let error = alice.rename_device(alice_id, "\u{200B} ").unwrap_err();
    assert!(error.to_string().contains("needs a name"), "{error}");
    let error = alice.rename_device(alice_id, &"x".repeat(101)).unwrap_err();
    assert!(error.to_string().contains("at most 100"), "{error}");
    let bob_id = id_of(&mut bob);
    let error = alice.rename_device(bob_id, "Mine now").unwrap_err();
    assert!(
        error.to_string().contains("isn't on your account"),
        "{error}"
    );
    assert_eq!(names(&mut alice), ["Studio Mac", "Work Laptop"]);

    // A device the kit added: said with its new name at once, before the next sync.
    let words = alice_secret.recovery_words();
    let kit_secret = AccountSecret::from_recovery_words(&words).unwrap();
    let mut kit = recover(
        &fixture.profile("kit"),
        NewAccount {
            server: &fixture.url,
            secret: &kit_secret,
            device_id: DeviceId::random(),
            device_name: "MacBook Pro",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        None,
    )
    .unwrap();
    let kit_id = id_of(&mut kit);
    assert_eq!(alice.sync().unwrap().kit_devices.len(), 1);
    alice.rename_device(kit_id, "Spare MacBook").unwrap();
    let told: Vec<_> = alice
        .kit_devices()
        .into_iter()
        .map(|device| device.name)
        .collect();
    assert_eq!(told, ["Spare MacBook"]);
}

#[test]
fn devices_added_with_the_recovery_kit_are_told_to_the_accounts_other_devices() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);

    // Added from another device, a laptop counts as that, and nobody is told.
    let mut laptop = add_device_from(&fixture, &mut alice, &alice_secret, "Laptop");
    let ways: Vec<_> = alice
        .devices()
        .unwrap()
        .into_iter()
        .map(|device| device.added_with)
        .collect();
    assert_eq!(ways, [Some(AddedWith::Setup), Some(AddedWith::Device)]);
    assert!(alice.sync().unwrap().kit_devices.is_empty());
    assert!(laptop.sync().unwrap().kit_devices.is_empty());

    // Someone with the kit's words adds a device: no other device was asked.
    let words = alice_secret.recovery_words();
    let kit_secret = AccountSecret::from_recovery_words(&words).unwrap();
    let mut stranger = recover(
        &fixture.profile("stranger"),
        NewAccount {
            server: &fixture.url,
            secret: &kit_secret,
            device_id: DeviceId::random(),
            device_name: "MacBook Pro",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        None,
    )
    .unwrap();
    let stranger_id = stranger
        .devices()
        .unwrap()
        .into_iter()
        .find(|device| device.current)
        .unwrap()
        .id;
    // Both devices that were there before hear of it, after their next sync; it doesn't
    // hear of itself.
    let told = alice.sync().unwrap().kit_devices;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].id, told[0].name.as_str()),
        (stranger_id, "MacBook Pro")
    );
    assert_eq!(told[0].added_with, Some(AddedWith::Kit));
    assert_eq!(laptop.sync().unwrap().kit_devices.len(), 1);
    assert!(stranger.sync().unwrap().kit_devices.is_empty());
    // Locked, with the check token its sync kept, a device asks the same, and nothing else.
    let locked = kit_devices_while_locked(&fixture.profile("alice"))
        .unwrap()
        .expect("the sync gave the server its token");
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].id, stranger_id);
    // Until something's done about it, it's still there after opening the vault again.
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &alice_secret, alice_signer).unwrap();
    assert_eq!(alice.kit_devices().len(), 1);

    // A device added after it wasn't there before it: it isn't news to that one.
    let mut desktop = add_device_from(&fixture, &mut laptop, &alice_secret, "Desktop");
    assert!(desktop.sync().unwrap().kit_devices.is_empty());

    // Alice says it was her on one device; the laptop still says so until it's removed.
    alice.dismiss_kit_device(stranger_id).unwrap();
    assert!(alice.kit_devices().is_empty());
    let locked = kit_devices_while_locked(&fixture.profile("alice")).unwrap();
    assert_eq!(
        locked.map(|devices| devices.len()),
        Some(0),
        "it was her: not said again"
    );
    assert!(alice.sync().unwrap().kit_devices.is_empty());
    assert_eq!(laptop.sync().unwrap().kit_devices.len(), 1);
    laptop.remove_device(stranger_id).unwrap();
    assert!(
        laptop.kit_devices().is_empty(),
        "gone at once, before the next sync"
    );
    assert!(laptop.sync().unwrap().kit_devices.is_empty());
    assert!(alice.sync().unwrap().kit_devices.is_empty());

    // A removed device's token stops working with it.
    assert!(
        kit_devices_while_locked(&fixture.profile("Laptop"))
            .unwrap()
            .is_some()
    );
    let laptop_id = laptop
        .devices()
        .unwrap()
        .into_iter()
        .find(|device| device.current)
        .unwrap()
        .id;
    alice.remove_device(laptop_id).unwrap();
    assert!(
        kit_devices_while_locked(&fixture.profile("Laptop"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_deleted_login_can_be_brought_back_for_30_days() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // Bank, shared with Bob to edit, gets a new password, then Alice deletes it.
    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::Edit).unwrap();
    alice.edit(bank, "second").unwrap();
    alice.delete(bank).unwrap();
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());

    // Both can see it in Recently Deleted, with who deleted it and until when it's kept.
    let rows = alice.deleted().unwrap().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].name.as_str(), rows[0].deleted_by.as_str()),
        ("Bank", "Alice")
    );
    assert_eq!(rows[0].kept_until - rows[0].deleted_at, 30 * 86_400);
    let rows = bob.deleted().unwrap().unwrap();
    assert_eq!(rows[0].item_id, bank);

    // Bob brings it back, as it last was; Alice gets it again.
    bob.undelete(bank).unwrap();
    assert_eq!(bob.open_item(bank).unwrap().1.password, "second");
    alice.sync().unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.password, "second");
    assert!(alice.deleted().unwrap().unwrap().is_empty());
    assert!(alice.history(bank).unwrap().len() >= 3);

    // Deleted again and then for good: it can't come back.
    alice.delete(bank).unwrap();
    assert_eq!(alice.deleted().unwrap().unwrap().len(), 1);
    alice.purge(bank).unwrap();
    assert!(alice.deleted().unwrap().unwrap().is_empty());
    assert!(alice.undelete(bank).is_err());
    bob.sync().unwrap();
    assert!(bob.deleted().unwrap().unwrap().is_empty());
}

#[test]
fn deleting_a_group_takes_away_what_only_it_gave() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();

    // Ops (Alice and Bob) edits Production, and has Bank and Production's Database too.
    alice.create_group("Ops", &[bob_id]).unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder_with_group("Production", "Ops", Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_identity.user_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("Database", "db");
    alice.add(Some("Production"), overview, details).unwrap();
    let database = alice.find_item("Database", None).unwrap();
    alice
        .share_item_with_group(database, "Ops", Role::View)
        .unwrap();
    let (overview, details) = login("Bank", "bank");
    let bank = alice.add(None, overview, details).unwrap();
    alice
        .share_item_with_group(bank, "Ops", Role::Edit)
        .unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap().len(), 2);

    // Not while it's the only manager of a folder: Infra, which Alice left to Ops.
    alice.create_folder("Infra").unwrap();
    alice
        .share_folder_with_group("Infra", "Ops", Role::Manage)
        .unwrap();
    alice.remove_from_folder("Infra", alice_id).unwrap();
    let error = alice.delete_group("Ops").unwrap_err();
    assert!(format!("{error:#}").contains("only manager"), "{error:#}");
    assert!(bob.delete_group("Ops").is_err(), "Bob isn't a manager");
    alice.share_folder("Infra", bob_id, Role::Manage).unwrap();

    // Deleted: Bob keeps Infra (his own now) but loses the rest; Alice's app gives
    // Production a new key.
    let generation = alice
        .profile()
        .folders
        .values()
        .map(|folder| folder.generation)
        .max()
        .unwrap();
    let summary = alice.delete_group("Ops").unwrap();
    assert_eq!(summary.rekey_problems, Vec::<String>::new());
    assert!(alice.groups().is_empty());
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());
    assert_eq!(bob.folders().unwrap(), ["Infra"]);
    assert!(bob.groups().is_empty());
    assert!(
        alice
            .profile()
            .folders
            .values()
            .any(|folder| folder.generation > generation)
    );

    // Logins that had a copy for Ops lose it when next saved, even by an editor.
    carol.sync().unwrap();
    carol.edit(database, "db-2").unwrap();
    assert!(carol.profile().items[&database].keys.groups.is_empty());
    alice.edit(bank, "bank-2").unwrap();
    assert_eq!(alice.profile().items[&bank].format, 2);
    assert!(
        alice
            .list()
            .unwrap()
            .iter()
            .all(|row| row.shared_with_groups.is_empty())
    );
}

/// Passbolt's exports give the database and its entries the color `#00000000`, and a login
/// that doesn't expire an empty `<ExpiryTime/>`. The keepass crate refused the first and
/// panicked on the second. The file comes from a copy of keepass changed to write both
/// that way.
#[test]
fn an_export_with_colors_and_times_as_passbolt_writes_them_imports() {
    use keystead_client::read_kdbx;

    let file = include_bytes!("fixtures/passbolt-export.kdbx");
    let logins = read_kdbx(file, "export-pass").unwrap();
    assert_eq!(logins.len(), 1);
    assert_eq!(logins[0].overview.name, "Wiki");
    assert_eq!(logins[0].overview.username, "alice");
    assert_eq!(logins[0].details.password, "wiki-pw");
}

#[test]
fn an_export_from_passbolt_or_keepass_imports_into_folders() {
    use keepass::{Database, DatabaseKey};
    use keystead_client::read_kdbx;

    // A Passbolt-style export: a login at the top, Production with a code as KeePassXC
    // stores it, and Production / Databases with one as KeePass stores it.
    let mut database = Database::new();
    {
        let mut root = database.root_mut();
        {
            let mut wiki = root.add_entry();
            wiki.set_unprotected("Title", "Wiki");
            wiki.set_unprotected("UserName", "alice");
            wiki.set_protected("Password", "wiki-pw");
            wiki.set_unprotected("URL", "https://wiki.example.com");
            wiki.set_unprotected("Description", "The team wiki");
            wiki.tags = vec!["docs".into()];
        }
        root.add_entry(); // empty: left out
        let mut production = root.add_group();
        production.name = "Production".into();
        {
            let mut aws = production.add_entry();
            aws.set_unprotected("Title", "AWS root");
            aws.set_unprotected("UserName", "root");
            aws.set_protected("Password", "aws-pw");
            aws.set_unprotected("Notes", "Break glass only");
            aws.set_protected(
                "otp",
                "otpauth://totp/AWS:root?secret=JBSWY3DPEHPK3PXP&issuer=AWS",
            );
            aws.set_unprotected("Account ID", "1234");
            // Protected, so a secret: a custom field, not the searchable description.
            aws.set_protected("Description", "the break-glass procedure");
        }
        let mut databases = production.add_group();
        databases.name = "Databases".into();
        let mut postgres = databases.add_entry();
        postgres.set_unprotected("Title", "Postgres");
        postgres.set_protected("Password", "pg-pw");
        postgres.set_protected("TimeOtp-Secret-Base32", "JBSWY3DPEHPK3PXP");
        postgres.set_unprotected("TimeOtp-Period", "30");
        postgres.set_unprotected("TimeOtp-Length", "8");
        postgres.set_unprotected("TimeOtp-Algorithm", "HMAC-SHA-256");
    }
    let mut file = Vec::new();
    database
        .save(&mut file, DatabaseKey::new().with_password("export-pass"))
        .unwrap();

    let error = read_kdbx(&file, "wrong").err().unwrap();
    assert!(format!("{error:#}").contains("passphrase"), "{error:#}");
    assert!(error.is::<keystead_client::WrongPassphrase>());
    let logins = read_kdbx(&file, "export-pass").unwrap();
    assert_eq!(logins.len(), 3);
    let aws = logins
        .iter()
        .find(|login| login.overview.name == "AWS root")
        .unwrap();
    assert_eq!(aws.folder.as_deref(), Some("Production"));
    // Fields of its own come as custom fields, not into the notes.
    assert_eq!(aws.details.notes, "Break glass only");
    let fields: Vec<(&str, &str)> = aws
        .details
        .fields
        .iter()
        .map(|field| (field.name.as_str(), field.value.as_str()))
        .collect();
    assert_eq!(
        fields,
        [
            ("Account ID", "1234"),
            ("Description", "the break-glass procedure")
        ]
    );
    assert!(aws.overview.description.is_empty());
    let wiki = logins
        .iter()
        .find(|login| login.overview.name == "Wiki")
        .unwrap();
    assert_eq!(wiki.overview.description, "The team wiki");
    assert!(wiki.details.fields.is_empty());
    assert!(aws.details.otp.starts_with("otpauth://totp/AWS:root"));
    let postgres = logins
        .iter()
        .find(|login| login.overview.name == "Postgres")
        .unwrap();
    assert_eq!(postgres.folder.as_deref(), Some("Production / Databases"));
    assert!(postgres.details.otp.contains("digits=8") && postgres.details.otp.contains("SHA256"));
    assert!(
        postgres.details.notes.is_empty(),
        "the code's fields aren't notes"
    );

    // Alice already has Production and her Wiki login: Production is reused, the Wiki
    // login left out, and Production / Databases is new.
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("Wiki", "old");
    let mut overview = overview;
    overview.username = "alice".into();
    alice.add(None, overview, details).unwrap();
    let plan = alice.plan_import(&logins, None).unwrap();
    let folders: Vec<(&str, bool, usize)> = plan
        .folders
        .iter()
        .map(|folder| (folder.name.as_str(), folder.new, folder.logins))
        .collect();
    assert_eq!(
        folders,
        [
            ("Production", false, 1),
            ("Production / Databases", true, 1)
        ]
    );
    assert_eq!((plan.own, plan.duplicates, plan.one_time_codes), (0, 1, 2));

    let summary = alice.import(&logins, None).unwrap();
    assert_eq!(
        (summary.added, summary.folders_created, summary.duplicates),
        (2, 1, 1)
    );
    let rows = alice.list().unwrap();
    let postgres = rows.iter().find(|row| row.name == "Postgres").unwrap();
    assert_eq!(postgres.folder.as_deref(), Some("Production / Databases"));
    assert!(postgres.has_one_time_code);
    assert_eq!(
        alice
            .one_time_code(postgres.id)
            .unwrap()
            .unwrap()
            .code
            .len(),
        8
    );
    // Importing again adds nothing.
    assert_eq!(alice.import(&logins, None).unwrap().added, 0);

    // Bob only views Production: its login is left out for him; the rest goes elsewhere.
    alice
        .share_folder("Production", bob.whoami().user_id, Role::View)
        .unwrap();
    bob.sync().unwrap();
    let plan = bob.plan_import(&logins, Some("Imported")).unwrap();
    assert_eq!(plan.view_only, [("Production".to_owned(), 1)]);
    assert!(
        plan.folders
            .iter()
            .any(|folder| folder.name == "Imported" && folder.new)
    );
}

#[test]
fn a_folder_inside_another_starts_out_shared_like_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // Production: Bob edits it, and Ops (Alice and Bob) views it.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice.create_group("Ops", &[bob_id]).unwrap();
    alice
        .share_folder_with_group("Production", "Ops", Role::View)
        .unwrap();

    let created = alice
        .create_folder_inside("Production", " Databases ", true)
        .unwrap();
    assert_eq!(created.name, "Production / Databases");
    assert_eq!(created.shared_with, ["Bob", "Ops (group)"]);
    assert!(created.problems.is_empty());
    let (people, groups) = alice.folder_sharing("Production / Databases").unwrap();
    let roles: Vec<(String, Role)> = people.into_iter().map(|p| (p.name, p.role)).collect();
    assert_eq!(
        roles,
        [
            ("Alice".to_owned(), Role::Manage),
            ("Bob".to_owned(), Role::Edit)
        ]
    );
    assert_eq!(groups[0].role, Role::View);
    bob.sync().unwrap();
    assert!(
        bob.folders()
            .unwrap()
            .contains(&"Production / Databases".to_owned())
    );

    // Private: only Alice. And the same name twice is refused.
    let private = alice
        .create_folder_inside("Production", "Root keys", false)
        .unwrap();
    assert!(private.shared_with.is_empty());
    bob.sync().unwrap();
    assert!(!bob.folders().unwrap().contains(&private.name));
    assert!(
        alice
            .create_folder_inside("Production", "Databases", true)
            .is_err()
    );
    assert!(alice.create_folder_inside("Nowhere", "X", true).is_err());
}

#[test]
fn a_login_moves_between_folders_and_who_had_it_only_there_loses_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let carol_id = carol_identity.user_id;

    // Production: Bob views. Staging: only Carol, who edits.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    alice.create_folder("Staging").unwrap();
    alice.share_folder("Staging", carol_id, Role::Edit).unwrap();
    let (overview, details) = login("Database", "db-pw");
    alice.add(Some("Production"), overview, details).unwrap();
    let database = alice.find_item("Database", None).unwrap();
    bob.sync().unwrap();
    assert!(
        bob.move_item(database, Some("Staging")).is_err(),
        "Bob only views it"
    );

    // To Staging: Bob loses it, and it's on Alice's passwords to change for him; Carol,
    // only in Staging, gets it.
    alice.move_item(database, Some("Staging")).unwrap();
    assert!(
        alice.move_item(database, Some("Staging")).is_err(),
        "already there"
    );
    bob.sync().unwrap();
    assert!(bob.list().unwrap().is_empty());
    alice.sync().unwrap();
    alice.sync().unwrap();
    let rows = alice.to_change().unwrap();
    assert_eq!((rows.len(), rows[0].user_name.as_str()), (1, "Bob"));
    carol.sync().unwrap();
    let rows = carol.list().unwrap();
    assert_eq!(rows[0].folder.as_deref(), Some("Staging"));
    assert_eq!(carol.open_item(database).unwrap().1.password, "db-pw");

    // Out of folders, as Alice's own: Carol loses it too, and can't move it back.
    alice.move_item(database, None).unwrap();
    carol.sync().unwrap();
    assert!(carol.list().unwrap().is_empty());
    let row = alice
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.id == database)
        .unwrap();
    assert_eq!(row.folder, None);
    assert!(carol.move_item(database, Some("Staging")).is_err());

    // Back into Production: Bob has it again, and isn't on the list any more.
    alice.move_item(database, Some("Production")).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].folder.as_deref(), Some("Production"));
    alice.sync().unwrap();
    assert!(
        alice
            .to_change()
            .unwrap()
            .iter()
            .all(|row| row.user_name != "Bob")
    );
    assert_eq!(alice.open_item(database).unwrap().1.password, "db-pw");
}

#[test]
fn renaming_a_folder_renames_the_folders_inside_it_for_everyone() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;

    // Production and Production / Databases, both shared with Bob; Bob's own folder
    // inside, which Alice only views.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .create_folder_inside("Production", "Databases", true)
        .unwrap();
    let (overview, details) = login("Database", "db-pw");
    alice
        .add(Some("Production / Databases"), overview, details)
        .unwrap();
    bob.sync().unwrap();
    bob.create_folder_inside("Production", "Bob's", false)
        .unwrap();
    bob.share_folder("Production / Bob's", alice_id, Role::View)
        .unwrap();
    assert!(
        bob.rename_folder("Production", "Prod").is_err(),
        "Bob only edits it"
    );

    let renamed = alice.rename_folder("Production", "Prod").unwrap();
    assert_eq!(renamed.name, "Prod");
    assert_eq!(renamed.kept, ["Production / Bob's"]);
    assert!(renamed.problems.is_empty());
    let expected = ["Prod", "Prod / Databases", "Production / Bob's"];
    assert_eq!(alice.folders().unwrap(), expected);

    // Bob's devices pick the new names up, and the logins in them still open.
    bob.sync().unwrap();
    assert_eq!(bob.folders().unwrap(), expected);
    let database = bob.find_item("Database", None).unwrap();
    assert_eq!(
        bob.list().unwrap()[0].folder.as_deref(),
        Some("Prod / Databases")
    );
    assert_eq!(bob.open_item(database).unwrap().1.password, "db-pw");

    // No two folders end up with one name.
    assert!(
        alice
            .rename_folder("Prod / Databases", "Production / Bob's")
            .is_err()
    );
    assert!(alice.rename_folder("Prod", " ").is_err());
}

#[test]
fn a_folder_moves_with_the_folders_inside_it_and_keeps_who_can_open_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;

    // Work / AWS with Work / AWS / Prod inside, Alice's alone; Clients, shared with Bob.
    alice.create_folder("Work").unwrap();
    alice.create_folder_inside("Work", "AWS", false).unwrap();
    alice
        .create_folder_inside("Work / AWS", "Prod", false)
        .unwrap();
    let (overview, details) = login("Console", "aws-pw");
    alice
        .add(Some("Work / AWS / Prod"), overview, details)
        .unwrap();
    alice.create_folder("Clients").unwrap();
    alice.share_folder("Clients", bob_id, Role::Edit).unwrap();

    let plan = alice.folder_move("Work / AWS", Some("Clients")).unwrap();
    assert_eq!(plan.name, "Clients / AWS");
    assert_eq!((plan.inside, plan.kept), (1, 0));
    assert!(!plan.seen_by_others, "nobody else can open AWS or Prod");

    // Not into itself or a folder inside it, nor where it is, nor anywhere unknown.
    for (folder, parent) in [
        ("Work / AWS", Some("Work / AWS")),
        ("Work / AWS", Some("Work / AWS / Prod")),
        ("Work / AWS", Some("Work")),
        ("Work / AWS", Some("Nowhere")),
        ("Nowhere", None),
    ] {
        assert!(
            alice.folder_move(folder, parent).is_err(),
            "{folder} into {parent:?}"
        );
        assert!(
            alice.move_folder(folder, parent).is_err(),
            "{folder} into {parent:?}"
        );
    }

    let moved = alice.move_folder("Work / AWS", Some("Clients")).unwrap();
    assert_eq!(moved.name, "Clients / AWS");
    assert!(moved.kept.is_empty() && moved.problems.is_empty());
    assert_eq!(
        alice.folders().unwrap(),
        ["Clients", "Clients / AWS", "Clients / AWS / Prod", "Work"]
    );
    let console = alice.find_item("Console", None).unwrap();
    assert_eq!(alice.open_item(console).unwrap().1.password, "aws-pw");
    // Bob, in Clients, doesn't get it.
    bob.sync().unwrap();
    assert_eq!(bob.folders().unwrap(), ["Clients"]);

    // Shared with Bob, who views it, it moves where he sees it; he can't move it himself.
    alice
        .share_folder("Clients / AWS", bob_id, Role::View)
        .unwrap();
    bob.sync().unwrap();
    assert!(
        bob.move_folder("Clients / AWS", None).is_err(),
        "Bob only views it"
    );
    // Bob's own folder inside it, which Alice only views, stays where it is.
    bob.create_folder_inside("Clients / AWS", "Bob's", false)
        .unwrap();
    bob.share_folder("Clients / AWS / Bob's", alice_id, Role::View)
        .unwrap();
    alice.sync().unwrap();
    let plan = alice.folder_move("Clients / AWS", None).unwrap();
    assert_eq!(plan.name, "AWS");
    assert_eq!((plan.inside, plan.kept), (1, 1));
    assert!(plan.seen_by_others);
    let moved = alice.move_folder("Clients / AWS", None).unwrap();
    assert_eq!(moved.kept, ["Clients / AWS / Bob's"]);
    let expected = [
        "AWS",
        "AWS / Prod",
        "Clients",
        "Clients / AWS / Bob's",
        "Work",
    ];
    assert_eq!(alice.folders().unwrap(), expected);
    bob.sync().unwrap();
    assert_eq!(
        bob.folders().unwrap(),
        ["AWS", "Clients", "Clients / AWS / Bob's"]
    );

    // Not beside a folder, or a level, with its name: Clients / AWS is a level now.
    alice.create_folder_inside("Work", "AWS", false).unwrap();
    assert!(alice.folder_move("Work / AWS", None).is_err());
    assert!(alice.folder_move("Work / AWS", Some("Clients")).is_err());

    // A level moves as a folder of yours, made first, with the folders inside it.
    alice.create_folder("Old / Thing").unwrap();
    let moved = alice.move_folder("Old", Some("Work")).unwrap();
    assert_eq!(moved.name, "Work / Old");
    let folders = alice.folders().unwrap();
    assert!(
        folders.contains(&"Work / Old".to_owned())
            && folders.contains(&"Work / Old / Thing".to_owned())
    );
    assert!(!folders.iter().any(|folder| folder.starts_with("Old")));

    // Nothing goes into or comes out of an archived folder.
    let (overview, details) = login("Legacy", "old-pw");
    alice
        .add(Some("Work / Old / Thing"), overview, details)
        .unwrap();
    alice.archive_folder("Work / Old", "Gone").unwrap();
    assert!(alice.folder_move("Work / Old", None).is_err());
    assert!(alice.folder_move("Work / Old / Thing", None).is_err());
    assert!(alice.folder_move("AWS", Some("Work / Old")).is_err());
}

#[test]
fn a_folder_and_the_ones_inside_it_are_deleted_deepest_first() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;

    // Tree, Tree / A and Tree / A / Deep are Alice's; Tree / Bob is Bob's, which she can
    // only view, so it can't go with them.
    alice.create_folder("Tree").unwrap();
    alice.create_folder_inside("Tree", "A", false).unwrap();
    alice
        .create_folder_inside("Tree / A", "Deep", false)
        .unwrap();
    for (folder, name) in [
        ("Tree / A", "One"),
        ("Tree / A / Deep", "Two"),
        ("Tree / A / Deep", "Three"),
    ] {
        let (overview, details) = login(name, "pw");
        alice.add(Some(folder), overview, details).unwrap();
    }
    bob.create_folder("Tree / Bob").unwrap();
    bob.share_folder("Tree / Bob", alice_id, Role::View)
        .unwrap();

    let plan = alice.folder_deletion(&["Tree"]).unwrap();
    assert_eq!(plan.folders.len(), 1);
    assert_eq!(
        (plan.folders[0].name.as_str(), plan.folders[0].logins),
        ("Tree", 0)
    );
    let inside: Vec<(&str, usize, bool)> = plan
        .inside
        .iter()
        .map(|folder| (folder.name.as_str(), folder.logins, folder.manage))
        .collect();
    assert_eq!(
        inside,
        [
            ("Tree / A", 1, true),
            ("Tree / A / Deep", 2, true),
            ("Tree / Bob", 0, false)
        ]
    );

    // A count that's changed stops it, after what went before: Deep goes first.
    let wrong = [
        ("Tree / A".to_owned(), 5),
        ("Tree / A / Deep".to_owned(), 2),
    ];
    let error = format!("{:#}", alice.delete_folders(&wrong).unwrap_err());
    assert!(error.contains("deleted 1 of the 2 folders"), "{error}");
    assert!(
        !alice
            .folders()
            .unwrap()
            .contains(&"Tree / A / Deep".to_owned())
    );

    let chosen = [("Tree".to_owned(), 0), ("Tree / A".to_owned(), 1)];
    alice.delete_folders(&chosen).unwrap();
    assert_eq!(alice.folders().unwrap(), ["Tree / Bob"]);
    assert!(alice.list().unwrap().is_empty());
}

#[test]
fn several_deleted_logins_come_back_at_once() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    alice.create_folder("Production").unwrap();
    let mut ids = Vec::new();
    for index in 0..60 {
        let (overview, details) = login(&format!("Login {index}"), &format!("pw-{index}"));
        let folder = (index % 2 == 0).then_some("Production");
        ids.push(alice.add(folder, overview, details).unwrap());
    }
    alice.delete_many(&ids).unwrap();
    let deleted: Vec<_> = alice
        .deleted()
        .unwrap()
        .unwrap()
        .iter()
        .map(|row| row.item_id)
        .collect();
    assert_eq!(deleted.len(), 60);

    // One is deleted for good meanwhile: it's left out, and the rest come back as they were.
    alice.purge(deleted[0]).unwrap();
    let mut heard = Vec::new();
    let summary = alice
        .undelete_many(&deleted, &mut |done, total| {
            heard.push((done, total));
            true
        })
        .unwrap();
    assert_eq!(
        summary,
        keystead_client::UndeletedMany {
            brought_back: 59,
            changed_first: 0,
            gone: 1
        }
    );
    assert_eq!(heard, [(0, 60), (50, 60), (60, 60)]);
    assert_eq!(alice.list().unwrap().len(), 59);
    assert!(alice.deleted().unwrap().unwrap().is_empty());
    let back = ids.iter().find(|id| **id != deleted[0]).unwrap();
    let (overview, details) = alice.open_item(*back).unwrap();
    let index: usize = overview.name.trim_start_matches("Login ").parse().unwrap();
    assert_eq!(details.password, format!("pw-{index}"));
}

#[test]
fn deleting_many_logins_says_how_many_are_done() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let mut ids = Vec::new();
    for index in 0..120 {
        let (overview, details) = login(&format!("Login {index}"), "pw");
        ids.push(alice.add(None, overview, details).unwrap());
    }
    let mut heard = Vec::new();
    let summary = alice
        .delete_many_reporting(&ids, &mut |done, total| heard.push((done, total)))
        .unwrap();
    assert_eq!(summary.deleted, 120);
    assert_eq!(heard, [(0, 120), (50, 120), (100, 120), (120, 120)]);
    assert!(alice.list().unwrap().is_empty());
}

#[test]
fn many_deleted_logins_go_for_good_a_hundred_at_a_time_until_stopped() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let mut ids = Vec::new();
    for index in 0..250 {
        let (overview, details) = login(&format!("Login {index}"), "pw");
        ids.push(alice.add(None, overview, details).unwrap());
    }
    alice.delete_many(&ids).unwrap();
    let deleted: Vec<_> = alice
        .deleted()
        .unwrap()
        .unwrap()
        .iter()
        .map(|row| row.item_id)
        .collect();
    assert_eq!(deleted.len(), 250);

    // Stopped after the first hundred: those are gone, the rest stay.
    let mut heard = Vec::new();
    let went = alice
        .purge_many(&deleted, &mut |done, total| {
            heard.push((done, total));
            done < 100
        })
        .unwrap();
    assert_eq!((went, heard), (100, vec![(0, 250), (100, 250)]));
    let left: Vec<_> = alice
        .deleted()
        .unwrap()
        .unwrap()
        .iter()
        .map(|row| row.item_id)
        .collect();
    assert_eq!(left, deleted[100..]);
    assert!(alice.undelete(deleted[0]).is_err());

    // Then the rest, to the end.
    let mut heard = Vec::new();
    let went = alice
        .purge_many(&left, &mut |done, _| {
            heard.push(done);
            true
        })
        .unwrap();
    assert_eq!((went, heard), (150, vec![0, 100, 150]));
    assert!(alice.deleted().unwrap().unwrap().is_empty());
}

#[test]
fn several_folders_are_asked_about_and_deleted_together() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);

    // Asked about: Clients, Clients / Acme (inside it, but asked about too) and Staging.
    // Clients / Acme / Old and Clients / Beta are inside them, not asked about.
    alice.create_folder("Clients").unwrap();
    alice.create_folder("Staging").unwrap();
    alice.create_folder("Production").unwrap();
    for (parent, name) in [
        ("Clients", "Acme"),
        ("Clients", "Beta"),
        ("Clients / Acme", "Old"),
    ] {
        alice.create_folder_inside(parent, name, false).unwrap();
    }
    for (folder, name) in [
        ("Clients / Acme", "Acme portal"),
        ("Clients / Acme / Old", "Old portal"),
        ("Staging", "Staging DB"),
        ("Staging", "Staging VPN"),
        ("Production", "Prod DB"),
    ] {
        let (overview, details) = login(name, "pw");
        alice.add(Some(folder), overview, details).unwrap();
    }

    let asked = ["Staging", "Clients", "Clients / Acme", "Staging"];
    let plan = alice.folder_deletion(&asked).unwrap();
    let counts = |folders: &[keystead_client::FolderContents]| {
        folders
            .iter()
            .map(|folder| (folder.name.clone(), folder.logins))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        counts(&plan.folders),
        [
            ("Staging".to_owned(), 2),
            ("Clients".to_owned(), 0),
            ("Clients / Acme".to_owned(), 1)
        ]
    );
    assert_eq!(
        counts(&plan.inside),
        [
            ("Clients / Acme / Old".to_owned(), 1),
            ("Clients / Beta".to_owned(), 0)
        ]
    );

    // Without those inside, Clients / Beta stays: Clients is only a step to it after.
    let chosen: Vec<(String, usize)> = plan
        .folders
        .iter()
        .map(|folder| (folder.name.clone(), folder.logins))
        .chain([("Clients / Acme / Old".to_owned(), 1)])
        .collect();
    alice.delete_folders(&chosen).unwrap();
    assert_eq!(alice.folders().unwrap(), ["Clients / Beta", "Production"]);
    assert_eq!(alice.deleted().unwrap().unwrap().len(), 4);
}

#[test]
fn deleting_folders_says_how_many_logins_have_gone() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);

    // Big has 120 logins, Big / Inner 3: Inner goes first, then Big's 50 at a time.
    alice.create_folder("Big").unwrap();
    alice.create_folder_inside("Big", "Inner", false).unwrap();
    for index in 0..123 {
        let folder = if index < 3 { "Big / Inner" } else { "Big" };
        let (overview, details) = login(&format!("Login {index}"), "pw");
        alice.add(Some(folder), overview, details).unwrap();
    }

    let mut heard = Vec::new();
    let chosen = [("Big".to_owned(), 120), ("Big / Inner".to_owned(), 3)];
    alice
        .delete_folders_reporting(&chosen, &mut |done, total| heard.push((done, total)))
        .unwrap();
    assert!(heard.iter().all(|&(_, total)| total == 123), "{heard:?}");
    let mut done: Vec<usize> = heard.iter().map(|&(done, _)| done).collect();
    done.dedup();
    assert_eq!(done, [0, 3, 53, 103, 123]);
    assert!(alice.folders().unwrap().is_empty());
    assert_eq!(alice.deleted().unwrap().unwrap().len(), 123);
}

#[test]
fn deleting_a_folder_deletes_its_logins_for_everyone() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let carol_id = carol_identity.user_id;

    // Old has two logins: Bob views the folder, and Carol has Router directly. Carol was
    // in Old too, so Server's password is on the list to change.
    alice.create_folder("Old").unwrap();
    alice.share_folder("Old", bob_id, Role::View).unwrap();
    alice.share_folder("Old", carol_id, Role::View).unwrap();
    alice.create_folder_inside("Old", "Keep", false).unwrap();
    for (name, password) in [("Server", "server-pw"), ("Router", "router-pw")] {
        let (overview, details) = login(name, password);
        alice.add(Some("Old"), overview, details).unwrap();
    }
    let router = alice.find_item("Router", None).unwrap();
    alice.share_item(router, carol_id, Role::View).unwrap();
    alice.remove_from_folder("Old", carol_id).unwrap();

    let plan = alice.folder_deletion(&["Old"]).unwrap();
    let old = &plan.folders[0];
    assert_eq!(
        (old.logins, old.to_change, plan.inside.as_slice()),
        (
            2,
            1,
            [keystead_client::FolderContents {
                name: "Old / Keep".into(),
                logins: 0,
                unreadable: 0,
                to_change: 0,
                manage: true
            }]
            .as_slice()
        )
    );
    bob.sync().unwrap();
    assert!(bob.delete_folder("Old", 2).is_err(), "Bob only views it");
    assert!(
        alice.delete_folder("Old", 1).is_err(),
        "it has another login than agreed to"
    );
    assert!(alice.folders().unwrap().contains(&"Old".to_owned()));

    assert_eq!(old.unreadable, 0);
    alice.delete_folder("Old", old.logins).unwrap();
    assert_eq!(alice.folders().unwrap(), ["Old / Keep"]);
    assert!(alice.list().unwrap().is_empty());
    assert!(alice.to_change().unwrap().is_empty());

    // Bob loses the folder, and Carol the login she had without it; nothing goes on their
    // passwords to change.
    bob.sync().unwrap();
    assert!(bob.folders().unwrap().is_empty());
    assert!(bob.list().unwrap().is_empty());
    assert!(bob.to_change().unwrap().is_empty());
    carol.sync().unwrap();
    assert!(carol.list().unwrap().is_empty());
    assert!(carol.to_change().unwrap().is_empty());

    // The logins went to Alice's Recently Deleted, and one comes back as hers alone.
    let deleted = alice.deleted().unwrap().unwrap();
    assert_eq!(deleted.len(), 2);
    alice.undelete(router).unwrap();
    let rows = alice.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].name.as_str(), rows[0].folder.as_deref()),
        ("Router", None)
    );
    assert_eq!(alice.open_item(router).unwrap().1.password, "router-pw");
    carol.sync().unwrap();
    assert!(
        carol.list().unwrap().is_empty(),
        "not back for those who had it"
    );
}

#[test]
fn an_export_opens_in_keepass_and_imports_back() {
    use keepass::config::KdfConfig;
    use keepass::{Database, DatabaseKey};
    use keystead_client::read_kdbx;

    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;

    // A login with everything in Production / Databases, an empty folder, one of Alice's
    // own, and one Bob shared with her.
    alice.create_folder("Production").unwrap();
    alice
        .create_folder_inside("Production", "Databases", false)
        .unwrap();
    alice.create_folder("Empty").unwrap();
    let (mut overview, mut details) = login("Postgres", "pg-pw");
    overview.username = "admin".into();
    overview.url = "https://db.example.com".into();
    overview.tags = vec!["db".into()];
    overview.description = "The main database".into();
    details.notes = "Primary\nsecond line".into();
    details.otp = "otpauth://totp/DB:admin?secret=JBSWY3DPEHPK3PXP&issuer=DB".into();
    details.fields = vec![keystead_core::items::CustomField {
        name: "Port".into(),
        value: "5432".into(),
    }];
    alice
        .add(Some("Production / Databases"), overview, details)
        .unwrap();
    let (overview, details) = login("Bank", "bank-pw");
    alice.add(None, overview, details).unwrap();
    let (overview, details) = login("Wiki", "wiki-pw");
    bob.add(None, overview, details).unwrap();
    let wiki = bob.find_item("Wiki", None).unwrap();
    bob.share_item(wiki, alice_id, Role::View).unwrap();
    alice.sync().unwrap();

    assert!(
        alice.export_kdbx("too short").is_err(),
        "the file holds every password"
    );
    let export = alice.export_kdbx("correct horse battery").unwrap();
    assert_eq!((export.logins, export.left_out), (3, 0));

    // KeePass sees the folders as groups, even the empty one, and Argon2id over 128 MiB.
    assert!(read_kdbx(&export.file, "wrong passphrase").is_err());
    let database = Database::open(
        &mut &export.file[..],
        DatabaseKey::new().with_password("correct horse battery"),
    )
    .unwrap();
    let groups: Vec<String> = database.root().groups().map(|g| g.name.clone()).collect();
    assert_eq!(groups.len(), 2);
    assert!(groups.contains(&"Production".into()) && groups.contains(&"Empty".into()));
    assert!(matches!(
        database.config.kdf_config,
        KdfConfig::Argon2id { memory, .. } if memory == 128 * 1024 * 1024
    ));
    // A custom field is a protected KeePass field, like the password; the description
    // isn't, like the name.
    let root = database.root();
    let production = root.groups().find(|g| g.name == "Production").unwrap();
    let databases = production.groups().next().unwrap();
    let entry = databases.entries().next().unwrap();
    assert!(entry.fields["Port"].is_protected());
    assert!(!entry.fields["Description"].is_protected());

    let mut logins = read_kdbx(&export.file, "correct horse battery").unwrap();
    logins.sort_by(|a, b| a.overview.name.cmp(&b.overview.name));
    let placed: Vec<(&str, Option<&str>)> = logins
        .iter()
        .map(|login| (login.overview.name.as_str(), login.folder.as_deref()))
        .collect();
    assert_eq!(
        placed,
        [
            ("Bank", None),
            ("Postgres", Some("Production / Databases")),
            ("Wiki", None)
        ]
    );
    let postgres = alice.find_item("Postgres", None).unwrap();
    let (overview, details) = alice.open_item(postgres).unwrap();
    assert_eq!(logins[1].overview.username, overview.username);
    assert_eq!(logins[1].overview.url, overview.url);
    assert_eq!(logins[1].overview.tags, overview.tags);
    assert_eq!(logins[1].overview.description, "The main database");
    assert_eq!(
        logins[1].details, details,
        "password, notes, one-time code and custom fields"
    );

    // Bob imports it: Wiki is already his, the rest is new.
    let summary = bob.import(&logins, None).unwrap();
    assert_eq!((summary.added, summary.duplicates), (2, 1));
    let copy = bob
        .find_item("Postgres", Some("Production / Databases"))
        .unwrap();
    assert_eq!(bob.open_item(copy).unwrap().1, details);
}

/// A new device for an account, with its own secret and key, as recovering makes.
fn new_device<'a>(
    fixture: &'a Fixture,
    secret: &'a AccountSecret,
    device_id: DeviceId,
    signer: Arc<dyn DeviceSigner>,
) -> NewAccount<'a> {
    NewAccount {
        server: &fixture.url,
        secret,
        device_id,
        device_name: "New Mac",
        signer,
    }
}

#[test]
fn recovering_with_the_owners_help_brings_back_what_was_shared_and_own_logins_in_escrow() {
    use keystead_client::{claim_recovery, finish_recovery, recovery_approved};

    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let carol_id = carol_identity.user_id;

    // Bob has Production himself, Staging through the Ops group, which he manages and
    // renamed, Wiki from Carol directly, and Bank of his own; he saved Database's password
    // twice. Escrow is on.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("Database", "db-pw");
    alice.add(Some("Production"), overview, details).unwrap();
    alice.create_group("Ops", &[bob_id, carol_id]).unwrap();
    alice.create_folder("Staging").unwrap();
    alice
        .share_folder_with_group("Staging", "Ops", Role::View)
        .unwrap();
    let (overview, details) = login("Staging DB", "staging-pw");
    alice.add(Some("Staging"), overview, details).unwrap();
    carol.sync().unwrap();
    let (overview, details) = login("Wiki", "wiki-pw");
    carol.add(None, overview, details).unwrap();
    let wiki = carol.find_item("Wiki", None).unwrap();
    carol.share_item(wiki, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("Bank", "bank-pw");
    bob.add(None, overview, details).unwrap();
    let database = bob.find_item("Database", None).unwrap();
    bob.edit(database, "db-pw-1b").unwrap();
    bob.edit(database, "db-pw-2").unwrap();
    alice.set_group_manager("Ops", bob_id, true).unwrap();
    bob.rename_group("Ops", "Operations").unwrap();
    bob.set_escrow(true).unwrap();
    assert!(bob.whoami().escrow);
    assert!(
        alice.set_escrow(true).is_err(),
        "the owner has the recovery kit"
    );
    assert_eq!(bob.list().unwrap().len(), 4);

    // Bob loses everything. Alice starts a recovery; his old device hears of it.
    let line = alice.start_recovery(bob_id, false).unwrap();
    assert!(alice.start_recovery(alice.whoami().user_id, false).is_err());
    bob.sync().unwrap();
    assert!(bob.whoami().recovering);

    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let device_id = DeviceId::random();
    let claim = claim_recovery(
        &line,
        &new_device(&fixture, &secret, device_id, signer.clone()),
    )
    .unwrap();
    assert_eq!((claim.user_id, claim.name.as_str()), (bob_id, "Bob"));
    assert!(!recovery_approved(&line).unwrap());
    let other = AccountSecret::generate();
    let thief = new_device(
        &fixture,
        &other,
        DeviceId::random(),
        Arc::new(SoftwareDeviceKey::generate()),
    );
    assert!(
        claim_recovery(&line, &thief).is_err(),
        "the line works once"
    );
    let waiting = alice.recovery_request(bob_id).unwrap().unwrap();
    assert!(waiting.claimed && waiting.escrow);
    // A wrong fingerprint is refused without showing the right one: the owner hears it
    // from Bob.
    let wrong = alice
        .approve_recovery(bob_id, "0000-0000-0000-0000-0000")
        .unwrap_err();
    assert!(!format!("{wrong:#}").contains(&claim.fingerprint));
    assert!(
        alice
            .approve_recovery(bob_id, "0000-0000-0000-0000-0000")
            .is_err()
    );
    let approved = alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
    assert!(approved.own_logins);
    assert!(recovery_approved(&line).unwrap());
    assert!(bob.sync().is_err(), "the old devices stop working");

    // The new device has Bob's own login at once, sealed again with his new keys, and
    // escrow on again.
    let mut new_bob = finish_recovery(
        &fixture.profile("new-bob"),
        new_device(&fixture, &secret, device_id, signer),
        &line,
    )
    .unwrap();
    new_bob.sync().unwrap();
    let names = |vault: &Vault| {
        let mut names: Vec<String> = vault
            .list()
            .unwrap()
            .into_iter()
            .map(|row| row.name)
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(&new_bob), ["Bank"]);
    new_bob.sync().unwrap();
    assert!(new_bob.whoami().escrow);

    // Alice's and Carol's apps give him the rest back, with new keys for what he had.
    alice.sync().unwrap();
    alice.sync().unwrap();
    carol.sync().unwrap();
    new_bob.sync().unwrap();
    assert_eq!(names(&new_bob), ["Bank", "Database", "Staging DB", "Wiki"]);
    let password = |vault: &Vault, name: &str| {
        let id = vault.find_item(name, None).unwrap();
        vault.open_item(id).unwrap().1.password.clone()
    };
    assert_eq!(
        password(&new_bob, "Database"),
        "db-pw-2",
        "signed with his old keys"
    );
    assert_eq!(password(&new_bob, "Bank"), "bank-pw");
    assert_eq!(password(&new_bob, "Wiki"), "wiki-pw");
    assert_eq!(password(&new_bob, "Staging DB"), "staging-pw");
    assert!(
        alice.to_change().unwrap().is_empty(),
        "it's the same person"
    );
    let row = alice
        .users()
        .unwrap()
        .into_iter()
        .find(|row| row.user_id == bob_id)
        .unwrap();
    assert!(row.keys_replaced && row.approved && row.escrow && !row.recovering);

    // What his old keys signed before still checks out, the version in history too; what
    // they sign from now on doesn't, even if a server passes it on.
    let old_keys = AccountKeys::derive(&bob_secret);
    let genuine = alice.profile().items[&database].clone();
    assert!(alice.profile().signed_by_author(&genuine));
    let history = alice.history(database).unwrap();
    assert_eq!(history.len(), 3, "Alice's version and both of Bob's");
    let alice_keys = AccountKeys::derive(&alice_secret);
    let none = GroupKeyring::default();
    let production = alice
        .profile()
        .find_folder(&alice_keys, &none, "Production")
        .unwrap();
    let folder_key = alice
        .profile()
        .folder_key(&alice_keys, &none, production)
        .unwrap();
    let (overview, details) = login("Database", "attackers-pw");
    for (id, version) in [(database, genuine.version + 1), (ItemId::random(), 1)] {
        let forged = EncryptedItem::seal_format_1(
            ItemVersion {
                id,
                folder_id: Some(production),
                owner: None,
                version,
                author: bob_id,
            },
            &folder_key,
            &old_keys,
            &overview,
            &details,
        )
        .unwrap();
        assert!(!alice.profile().signed_by_author(&forged));
    }
    let operations = alice.profile().find_group("Operations").unwrap();
    let (group, latest) = alice.profile().team_group(operations).unwrap();
    let mut entries = group.entries.clone();
    let mut forged = latest.next();
    forged.name = "Pwned".into();
    forged.sign(bob_id, &old_keys);
    entries.push(forged);
    assert!(alice.profile().verify_group(&entries).is_err());

    // He can save again, and everyone checks his new signature.
    let database = new_bob.find_item("Database", None).unwrap();
    new_bob.edit(database, "db-pw-3").unwrap();
    alice.sync().unwrap();
    assert_eq!(password(&alice, "Database"), "db-pw-3");
}

#[test]
fn without_escrow_only_what_was_shared_comes_back_and_a_recovery_can_be_cancelled() {
    use keystead_client::{claim_recovery, finish_recovery, recovery_approved};

    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    let (overview, details) = login("Database", "db-pw");
    alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("Bank", "bank-pw");
    bob.add(None, overview, details).unwrap();

    // A recovery Bob didn't ask for: he cancels it from his device, and the line is dead.
    let line = alice.start_recovery(bob_id, false).unwrap();
    bob.sync().unwrap();
    bob.cancel_recovery(bob_id).unwrap();
    assert!(recovery_approved(&line).is_err());
    assert!(alice.recovery_request(bob_id).unwrap().is_none());

    // A real one, without escrow: Production comes back, Bank doesn't.
    let line = alice.start_recovery(bob_id, false).unwrap();
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let device_id = DeviceId::random();
    let claim = claim_recovery(
        &line,
        &new_device(&fixture, &secret, device_id, signer.clone()),
    )
    .unwrap();
    let approved = alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
    assert!(!approved.own_logins);
    let mut new_bob = finish_recovery(
        &fixture.profile("new-bob"),
        new_device(&fixture, &secret, device_id, signer),
        &line,
    )
    .unwrap();
    alice.sync().unwrap();
    new_bob.sync().unwrap();
    let names: Vec<String> = new_bob
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(names, ["Database"]);
}

#[test]
fn escrow_brings_back_folders_only_they_could_open_after_every_recovery() {
    use keystead_client::{claim_recovery, finish_recovery};

    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let alice_id = alice.whoami().user_id;

    // Bob keeps Personal and Notes to himself, and shares Team with Alice. Personal is
    // older than his escrow and Notes newer; renaming Personal gives it a new key.
    bob.create_folder("Personal").unwrap();
    let (overview, details) = login("Router", "router-pw");
    bob.add(Some("Personal"), overview, details).unwrap();
    bob.set_escrow(true).unwrap();
    bob.create_folder("Notes").unwrap();
    let (overview, details) = login("Locker", "locker-pw");
    bob.add(Some("Notes"), overview, details).unwrap();
    bob.create_folder("Team").unwrap();
    let (overview, details) = login("Printer", "printer-pw");
    bob.add(Some("Team"), overview, details).unwrap();
    bob.sync().unwrap();
    bob.share_folder("Team", alice_id, Role::Edit).unwrap();
    bob.rename_folder("Personal", "Home").unwrap();
    bob.sync().unwrap();

    // A recovery, and how many folders the new device gave new keys on its first sync.
    let recover = |alice: &mut Vault, profile: &str, escrow: bool| -> (Vault, usize) {
        let line = alice.start_recovery(bob_id, false).unwrap();
        let secret = AccountSecret::generate();
        let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
        let device_id = DeviceId::random();
        let claim = claim_recovery(
            &line,
            &new_device(&fixture, &secret, device_id, signer.clone()),
        )
        .unwrap();
        let approved = alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
        assert_eq!(approved.own_logins, escrow);
        let mut vault = finish_recovery(
            &fixture.profile(profile),
            new_device(&fixture, &secret, device_id, signer),
            &line,
        )
        .unwrap();
        let rekeyed = vault.sync().unwrap().rekeyed;
        (vault, rekeyed)
    };
    let names = |vault: &Vault| {
        let mut names: Vec<String> = vault
            .list()
            .unwrap()
            .into_iter()
            .map(|row| row.name)
            .collect();
        names.sort();
        names
    };
    let password = |vault: &Vault, name: &str| {
        let id = vault.find_item(name, None).unwrap();
        vault.open_item(id).unwrap().1.password.clone()
    };

    // He loses everything. His own folders are back on the new device at once, under
    // their new name, with new keys, as the lost device had the old ones. Team, which
    // Alice can open, waits for her app to give it back.
    let (mut new_bob, rekeyed) = recover(&mut alice, "new-bob", true);
    assert_eq!(new_bob.folders().unwrap(), ["Home", "Notes"]);
    assert_eq!(rekeyed, 2);
    assert_eq!(names(&new_bob), ["Locker", "Router"]);
    assert_eq!(password(&new_bob, "Router"), "router-pw");
    assert_eq!(password(&new_bob, "Locker"), "locker-pw");
    alice.sync().unwrap();
    new_bob.sync().unwrap();
    assert_eq!(new_bob.folders().unwrap(), ["Home", "Notes", "Team"]);
    assert_eq!(password(&new_bob, "Printer"), "printer-pw");

    // They got new keys, and those went back in escrow, sealed with his new personal key:
    // they come back after another recovery too.
    let (mut newer_bob, _) = recover(&mut alice, "newer-bob", true);
    assert_eq!(newer_bob.folders().unwrap(), ["Home", "Notes"]);
    assert_eq!(password(&newer_bob, "Router"), "router-pw");
    assert!(
        alice.to_change().unwrap().is_empty(),
        "it's the same person"
    );

    // Without escrow they don't.
    alice.sync().unwrap();
    newer_bob.sync().unwrap();
    newer_bob.set_escrow(false).unwrap();
    let (mut last_bob, _) = recover(&mut alice, "last-bob", false);
    assert!(last_bob.folders().unwrap().is_empty());
    alice.sync().unwrap();
    last_bob.sync().unwrap();
    assert_eq!(last_bob.folders().unwrap(), ["Team"]);
}

/// A new device's keys for recovering, sent with the line, and the owner's approval of them.
struct ApprovedDevice {
    line: keystead_client::RecoveryLine,
    secret: AccountSecret,
    signer: Arc<dyn DeviceSigner>,
    device_id: DeviceId,
    own_logins: bool,
}

/// Starts a recovery for `user`, sends a new device's keys, and has the owner approve them.
fn approve_new_device(fixture: &Fixture, owner: &mut Vault, user: UserId) -> ApprovedDevice {
    let line = owner.start_recovery(user, false).unwrap();
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let device_id = DeviceId::random();
    let claim = keystead_client::claim_recovery(
        &line,
        &new_device(fixture, &secret, device_id, signer.clone()),
    )
    .unwrap();
    let approved = owner.approve_recovery(user, &claim.fingerprint).unwrap();
    ApprovedDevice {
        line,
        secret,
        signer,
        device_id,
        own_logins: approved.own_logins,
    }
}

/// Signs the approved device in, keeps its profile and syncs.
fn finish(fixture: &Fixture, device: &ApprovedDevice, profile: &str) -> Vault {
    let mut vault = keystead_client::finish_recovery(
        &fixture.profile(profile),
        new_device(
            fixture,
            &device.secret,
            device.device_id,
            device.signer.clone(),
        ),
        &device.line,
    )
    .unwrap();
    vault.sync().unwrap();
    vault
}

fn sorted_names(vault: &Vault) -> Vec<String> {
    let mut names: Vec<String> = vault
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect();
    names.sort();
    names
}

#[test]
fn a_recovery_the_new_device_never_finished_can_be_done_again_losing_nothing() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let (overview, details) = login("Bank", "bank-pw");
    bob.add(None, overview, details).unwrap();
    bob.create_folder("Personal").unwrap();
    let (overview, details) = login("Router", "router-pw");
    bob.add(Some("Personal"), overview, details).unwrap();
    bob.set_escrow(true).unwrap();

    // The owner approves a new device that never finishes: Touch ID cancelled, say.
    let lost = approve_new_device(&fixture, &mut alice, bob_id);
    assert!(lost.own_logins);
    // So the owner helps again, and everything still comes back, escrow included.
    let device = approve_new_device(&fixture, &mut alice, bob_id);
    assert!(device.own_logins, "the escrowed key stayed");
    let mut new_bob = finish(&fixture, &device, "new-bob");
    new_bob.sync().unwrap();
    assert_eq!(sorted_names(&new_bob), ["Bank", "Router"]);
    assert_eq!(new_bob.folders().unwrap(), ["Personal"]);
    assert!(new_bob.whoami().escrow);
}

#[test]
fn removing_someone_still_waiting_after_a_recovery_lists_what_they_saw() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    let (overview, details) = login("Database", "db-pw");
    alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();

    // Bob recovers, and is removed before anyone gives him Production back: he saw it.
    let _device = approve_new_device(&fixture, &mut alice, bob_id);
    alice.remove_user(bob_id).unwrap();
    let rows = alice.to_change().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].name.as_str(), rows[0].user_id),
        ("Database", bob_id)
    );
}

#[test]
fn a_recovered_member_gets_a_folder_back_through_the_group_restored_first() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();

    // Shared is shared with two groups Bob is in; Carol is only in the one the server
    // lists second.
    let blue = alice.create_group("Blue", &[bob_id]).unwrap();
    let green = alice.create_group("Green", &[bob_id]).unwrap();
    let second = if blue.to_string() > green.to_string() {
        "Blue"
    } else {
        "Green"
    };
    alice.add_to_group(second, carol_identity.user_id).unwrap();
    alice.create_folder("Shared").unwrap();
    for group in ["Blue", "Green"] {
        alice
            .share_folder_with_group("Shared", group, Role::View)
            .unwrap();
    }
    let (overview, details) = login("Printer", "printer-pw");
    alice.add(Some("Shared"), overview, details).unwrap();
    carol.sync().unwrap();

    // Bob recovers; only Carol's app gives him a group back, the second one.
    let device = approve_new_device(&fixture, &mut alice, bob_id);
    carol.sync().unwrap();
    let new_bob = finish(&fixture, &device, "new-bob");
    assert_eq!(new_bob.folders().unwrap(), ["Shared"]);
    let printer = new_bob.find_item("Printer", None).unwrap();
    assert_eq!(new_bob.open_item(printer).unwrap().1.password, "printer-pw");
}

#[test]
fn escrow_and_approvals_take_the_right_signatures() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        alice_signer,
        bob_secret,
        bob_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let alice_keys = AccountKeys::derive(&alice_secret);
    let bob_keys = AccountKeys::derive(&bob_secret);

    // Bob is approved already: approving him again is refused.
    assert!(alice.approve(bob_id, &bob.whoami().fingerprint).is_err());

    // The server keeps a personal key in escrow only with its owner's own agreement.
    let mut as_bob = Client::new(&fixture.url);
    as_bob
        .sign_in(bob.profile().device_id, bob_signer.as_ref())
        .unwrap();
    let forged = EscrowRequest {
        wrapped_key: bob_keys
            .wrap_personal_key_for(&alice_keys.public(), bob_id)
            .unwrap(),
        consent: escrow_consent(&alice_keys, bob_id, (0, 1)),
        sequence: 1,
    };
    assert!(as_bob.put::<_, ()>("/v1/escrow", &forged).is_err());
    bob.sync().unwrap();
    assert!(!bob.whoami().escrow);

    // Escrow can't change while a recovery is waiting.
    alice.start_recovery(bob_id, false).unwrap();
    bob.sync().unwrap();
    assert!(bob.set_escrow(true).is_err());
    bob.cancel_recovery(bob_id).unwrap();
    bob.set_escrow(true).unwrap();
    assert!(bob.whoami().escrow);

    // Keys after a recovery come only with the recovery's approval, not a plain one.
    let device = approve_new_device(&fixture, &mut alice, bob_id);
    let mut as_alice = Client::new(&fixture.url);
    as_alice
        .sign_in(alice.profile().device_id, alice_signer.as_ref())
        .unwrap();
    let mut entry =
        DirectoryEntry::new(bob_id, "Bob", AccountKeys::derive(&device.secret).public());
    entry.revision = 7;
    entry.approve(&alice_keys);
    let request = ApprovalRequest {
        approval: entry.approval.clone().unwrap(),
    };
    assert!(
        as_alice
            .post::<_, ()>(&format!("/v1/users/{bob_id}/approval"), &request)
            .is_err()
    );

    // Bob had agreed to escrow with his earlier keys, so his new device agrees again,
    // whether or not anything of his own was there to come back.
    let new_bob = finish(&fixture, &device, "new-bob");
    assert!(new_bob.whoami().escrow);
}

#[test]
fn signing_out_their_devices_stops_a_lost_one_cancelling_and_the_kit_still_works() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;

    // The owner signs Bob's devices out as the recovery starts: a lost one can't cancel it.
    let line = alice.start_recovery(bob_id, true).unwrap();
    assert!(bob.sync().is_err());
    assert!(bob.cancel_recovery(bob_id).is_err());
    assert!(!keystead_client::recovery_approved(&line).unwrap());

    // If Bob didn't ask for it, his recovery kit gets him back in, and he can cancel.
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let owner_fingerprint = alice.whoami().fingerprint;
    let mut back = recover(
        &fixture.profile("bob-again"),
        NewAccount {
            server: &fixture.url,
            secret: &bob_secret,
            device_id: DeviceId::random(),
            device_name: "Bob's other Mac",
            signer,
        },
        Some(&owner_fingerprint),
    )
    .unwrap();
    assert!(back.whoami().recovering);
    back.cancel_recovery(bob_id).unwrap();
    assert!(keystead_client::recovery_approved(&line).is_err());
}

/// The first Password Health check scores many passwords at once, spread over threads,
/// each verdict going to its own login.
#[test]
fn password_health_scores_many_passwords_each_for_its_own_login() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let logins: Vec<ImportedLogin> = (0..300)
        .map(|index| {
            let (overview, details) = login(
                &format!("Login {index}"),
                &if index % 3 == 0 {
                    format!("password{index}")
                } else {
                    keystead_client::generate_password()
                },
            );
            ImportedLogin {
                folder: None,
                overview,
                details,
            }
        })
        .collect();
    alice.import(&logins, None).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let health = alice.password_health(now).unwrap();
    assert_eq!(health.checked, 300);
    let weak: std::collections::BTreeSet<String> = health
        .rows
        .iter()
        .filter(|row| row.weak)
        .map(|row| row.name.clone())
        .collect();
    let expected: std::collections::BTreeSet<String> = (0..300)
        .step_by(3)
        .map(|index| format!("Login {index}"))
        .collect();
    assert_eq!(weak, expected);
}

#[test]
fn password_health_lists_weak_reused_and_old_passwords_you_can_change() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    let shared = "Hn3$wQ8z!Pc5#rT1vY6b";
    for (name, password) in [
        ("Database", "Xq7#mV2p!Lr9@zK4tW8s"),
        ("Router", "password1"),
        ("Mail", shared),
        ("Billing", shared),
    ] {
        let (overview, details) = login(name, password);
        alice.add(Some("Production"), overview, details).unwrap();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let summary =
        |health: &keystead_client::PasswordHealth| -> Vec<(String, bool, Vec<String>, bool)> {
            health
                .rows
                .iter()
                .map(|row| {
                    (
                        row.name.clone(),
                        row.weak,
                        row.reused_with.clone(),
                        row.old_since.is_some(),
                    )
                })
                .collect()
        };
    let s = |text: &str| text.to_owned();

    let health = alice.password_health(now).unwrap();
    assert_eq!((health.checked, health.ages_known), (4, true));
    assert_eq!(
        summary(&health),
        [
            (s("Billing"), false, vec![s("Mail")], false),
            (s("Mail"), false, vec![s("Billing")], false),
            (s("Router"), true, vec![], false),
        ]
    );

    // A year on, every one of them is old too.
    let later = alice
        .password_health(now + keystead_client::OLD_AFTER_SECONDS + 60)
        .unwrap();
    let names: Vec<&str> = later.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Billing", "Mail", "Router", "Database"]);
    assert!(later.rows.iter().all(|row| row.old_since.is_some()));

    // Bob can only view Production: nothing of it is his to change, but his own login with
    // the same password as two in it shows as reused.
    bob.sync().unwrap();
    let (overview, details) = login("Personal mail", shared);
    bob.add(None, overview, details).unwrap();
    let health = bob.password_health(now).unwrap();
    assert_eq!(health.checked, 1);
    assert_eq!(
        summary(&health),
        [(
            s("Personal mail"),
            false,
            vec![s("Billing"), s("Mail")],
            false
        )]
    );

    // Archived, Router's weak password is no longer listed, and Billing isn't either; Mail,
    // in use, still shares its password with Billing.
    for name in ["Router", "Billing"] {
        let id = alice.find_item(name, None).unwrap();
        alice.archive(id, "Account closed").unwrap();
    }
    let health = alice.password_health(now).unwrap();
    assert_eq!(health.checked, 2);
    assert_eq!(
        summary(&health),
        [(s("Mail"), false, vec![s("Billing")], false)]
    );
    let router = alice.find_item("Router", None).unwrap();
    let row = alice
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.id == router)
        .unwrap();
    assert!(row.archived_at.is_some_and(|at| at >= now));
    assert_eq!(row.archive_reason, "Account closed");
    // Archiving again keeps when; a new reason replaces the old one. Unarchived, it's back.
    let at = row.archived_at;
    alice.archive(router, "Blocked by their admin").unwrap();
    let row = alice
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.id == router)
        .unwrap();
    assert_eq!(
        (row.archived_at, row.archive_reason.as_str()),
        (at, "Blocked by their admin")
    );
    alice.unarchive(router).unwrap();
    let health = alice.password_health(now).unwrap();
    assert!(
        health
            .rows
            .iter()
            .any(|row| row.name == "Router" && row.weak)
    );
    // Bob can only view Production, so he can't archive what's in it.
    bob.sync().unwrap();
    let database = bob.find_item("Database", None).unwrap();
    assert!(bob.archive(database, "").is_err());
}

#[test]
fn password_health_tells_apart_logins_with_the_same_name() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    alice.create_folder("Work").unwrap();
    let shared = "Hn3$wQ8z!Pc5#rT1vY6b";
    let named = |name: &str, username: &str| {
        let (mut overview, details) = login(name, shared);
        overview.username = username.into();
        (overview, details)
    };
    // Two GitHubs in Work, told apart by username, and one in no folder.
    for (folder, username) in [
        (Some("Work"), "alice"),
        (Some("Work"), "alice-bot"),
        (None, "alice"),
    ] {
        let (overview, details) = named("GitHub", username);
        alice.add(folder, overview, details).unwrap();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let reused =
        |health: &keystead_client::PasswordHealth| -> Vec<(String, Option<String>, Vec<String>)> {
            health
                .rows
                .iter()
                .map(|row| {
                    (
                        row.username.clone(),
                        row.folder.clone(),
                        row.reused_with.clone(),
                    )
                })
                .collect()
        };
    let s = |text: &str| text.to_owned();
    // Each name comes with that login's id, in the same order.
    let health = alice.password_health(now).unwrap();
    let listed = alice.list().unwrap();
    for row in &health.rows {
        let places: Vec<(Option<String>, String)> = row
            .reused_ids
            .iter()
            .map(|id| {
                let login = listed.iter().find(|login| login.id == *id).unwrap();
                (login.folder.clone(), login.username.clone())
            })
            .collect();
        let expected: Vec<(Option<String>, String)> = row
            .reused_with
            .iter()
            .map(|label| match label.as_str() {
                "GitHub (no folder)" => (None, s("alice")),
                "GitHub (Work, alice)" => (Some(s("Work")), s("alice")),
                _ => (Some(s("Work")), s("alice-bot")),
            })
            .collect();
        assert_eq!(places, expected);
    }
    let mut found = reused(&health);
    found.sort();
    assert_eq!(
        found,
        [
            (
                s("alice"),
                None,
                vec![s("GitHub (Work, alice)"), s("GitHub (Work, alice-bot)")]
            ),
            (
                s("alice"),
                Some(s("Work")),
                vec![s("GitHub (Work, alice-bot)"), s("GitHub (no folder)")]
            ),
            (
                s("alice-bot"),
                Some(s("Work")),
                vec![s("GitHub (Work, alice)"), s("GitHub (no folder)")]
            ),
        ]
    );

    // Bob's own GitHub, beside one Alice shares with him directly: hers is "from Alice". A
    // differently named login with the same password goes by its name alone.
    let (overview, details) = named("GitHub", "alice");
    let id = alice.add(None, overview, details).unwrap();
    alice
        .share_item(id, bob.whoami().user_id, Role::View)
        .unwrap();
    bob.sync().unwrap();
    let (overview, details) = named("GitHub", "bob");
    bob.add(None, overview, details).unwrap();
    let (overview, details) = named("Mail", "bob");
    bob.add(None, overview, details).unwrap();
    let mut found = reused(&bob.password_health(now).unwrap());
    found.sort();
    assert_eq!(
        found,
        [
            // Mail's: the two GitHubs, told apart by where they are.
            (
                s("bob"),
                None,
                vec![s("GitHub (from Alice)"), s("GitHub (no folder)")]
            ),
            // GitHub's: Alice's, and Mail by its name.
            (s("bob"), None, vec![s("GitHub (from Alice)"), s("Mail")]),
        ]
    );
}

/// Counts what a device key signs: a Mac's asks for Touch ID each time.
struct CountingSigner {
    key: SoftwareDeviceKey,
    signed: AtomicU32,
}

impl DeviceSigner for CountingSigner {
    fn public_key(&self) -> DevicePublicKey {
        self.key.public()
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes> {
        self.signed.fetch_add(1, Ordering::Relaxed);
        Ok(self.key.sign(message))
    }
}

#[test]
fn a_session_renews_without_the_device_key() {
    let fixture = Fixture::start();
    let signer = Arc::new(CountingSigner {
        key: SoftwareDeviceKey::generate(),
        signed: AtomicU32::new(0),
    });
    let alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &AccountSecret::generate(),
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: signer.clone(),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let mut client = Client::new(&fixture.url);
    let first = client
        .sign_in(alice.profile().device_id, signer.as_ref())
        .unwrap();
    let signed = signer.signed.load(Ordering::Relaxed);

    let renewed = client.renew().unwrap();
    assert_ne!(renewed.token, first.token);
    let devices: keystead_core::api::DeviceList = client.get("/v1/devices", &[]).unwrap();
    assert_eq!(devices.devices.len(), 1);
    assert_eq!(signer.signed.load(Ordering::Relaxed), signed);
}

#[test]
fn folders_and_groups_keep_signed_lists_of_who_is_in_them() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();

    // A folder starts with its maker; sharing it and giving it a new key each sign the
    // next entry.
    let folder = alice.create_folder("Production").unwrap();
    let latest = |vault: &Vault| vault.profile().folders[&folder].entries.last().cloned();
    assert_eq!(latest(&alice).unwrap().members, [alice_id]);
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    bob.sync().unwrap();
    let entry = latest(&bob).unwrap();
    assert_eq!((entry.revision, entry.generation), (3, 0));
    assert_eq!(entry.members, [alice_id, bob_id, carol_id]);
    alice.remove_from_folder("Production", carol_id).unwrap();
    alice.sync().unwrap();
    bob.sync().unwrap();
    let entry = latest(&bob).unwrap();
    assert_eq!((entry.revision, entry.generation), (4, 1));
    assert_eq!(entry.members, [alice_id, bob_id]);

    // A group's entries name its members too.
    alice.create_group("Ops", &[bob_id]).unwrap();
    let members = |vault: &Vault| {
        let (_, latest) = vault
            .profile()
            .team_group(vault.profile().find_group("Ops").unwrap())
            .unwrap();
        latest.members.clone().unwrap()
    };
    assert_eq!(members(&alice), [alice_id, bob_id]);
    alice.add_to_group("Ops", carol_id).unwrap();
    alice.sync().unwrap();
    assert_eq!(members(&alice), [alice_id, bob_id, carol_id]);
    alice.remove_from_group("Ops", carol_id).unwrap();
    bob.sync().unwrap();
    assert_eq!(members(&bob), [alice_id, bob_id]);

    // Someone in a group the folder is shared with can share it on, and it still checks
    // out for everyone, also once the group is gone.
    alice
        .share_folder_with_group("Production", "Ops", Role::Manage)
        .unwrap();
    alice.remove_from_folder("Production", bob_id).unwrap();
    alice.sync().unwrap();
    bob.sync().unwrap();
    bob.share_folder("Production", carol_id, Role::View)
        .unwrap();
    alice.sync().unwrap();
    let summary = alice.delete_group("Ops").unwrap();
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    let summary = alice.sync().unwrap();
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    let mut carol = carol;
    carol.sync().unwrap();
    assert_eq!(latest(&carol).unwrap().members, [alice_id, carol_id]);
    assert!(latest(&carol).unwrap().groups.is_empty());
}

#[test]
fn a_lying_server_cant_get_a_folders_key_handed_to_someone_outside_it() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    // Carol is approved, like anyone on the team, but nobody shared this folder with her.
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    let folder = alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("Database", "hunter2");
    alice.add(Some("Production"), overview, details).unwrap();

    // The server lists her as a member who recovered and waits for her copy of the key.
    fixture.lie(&format!(
        "INSERT INTO members (user_id, folder_id, joined_seq, wrapped_key, role, pending)
         SELECT {carol_id}, folder_id, joined_seq, wrapped_key, role, 1 FROM members
         WHERE user_id = {bob_id} AND folder_id = '{folder}'"
    ));
    let summary = alice.sync().unwrap();
    assert_eq!(summary.restored, 0);
    assert!(
        summary
            .rekey_problems
            .iter()
            .any(|problem| problem.contains("aren't among this folder's signed members")),
        "{:?}",
        summary.rekey_problems
    );

    // Then as an ordinary member of a folder that needs a new key.
    fixture.lie(&format!(
        "UPDATE members SET pending = 0 WHERE user_id = {carol_id};
         UPDATE folders SET needs_rekey = 1 WHERE id = '{folder}'"
    ));
    let summary = alice.sync().unwrap();
    assert_eq!(summary.rekeyed, 0);
    assert!(
        summary
            .rekey_problems
            .iter()
            .any(|problem| problem.contains("Don't trust this server")),
        "{:?}",
        summary.rekey_problems
    );
    assert_eq!(alice.profile().folders[&folder].generation, 0);

    // Either way, nothing was made for her.
    let _ = carol.sync();
    assert!(carol.list().unwrap().is_empty());
}

#[test]
fn a_folder_from_before_signed_members_gets_them_from_a_manager() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let owner_fingerprint = alice.whoami().fingerprint;
    let folder = alice.create_folder("Old").unwrap();
    alice.share_folder("Old", bob_id, Role::Edit).unwrap();
    // As a server that has just been updated holds it: nobody has signed for it.
    fixture.lie("DELETE FROM folder_entries");

    let device = |secret, name| NewAccount {
        server: &fixture.url,
        secret,
        device_id: DeviceId::random(),
        device_name: name,
        signer: Arc::new(SoftwareDeviceKey::generate()),
    };
    // Bob can open it, but until it's signed for, nothing new goes into it: a folder
    // that only its key vouches for could be anyone's.
    let mut bob = recover(
        &fixture.profile("bob-2"),
        device(&bob_secret, "Bob's new Mac"),
        Some(&owner_fingerprint),
    )
    .unwrap();
    bob.sync().unwrap();
    assert!(bob.profile().folders[&folder].entries.is_empty());
    let (overview, details) = login("Database", "hunter2");
    let error = bob
        .add(Some("Old"), overview.clone(), details.clone())
        .err()
        .unwrap();
    assert!(
        format!("{error:#}").contains("nobody has signed for this folder's members yet"),
        "{error:#}"
    );

    // Alice manages it: her next sync signs for who's in it, once. (On a server as old as
    // that, her other device kept no copy of what it had seen of the folder.)
    fixture.lie("DELETE FROM seen_copies");
    let mut alice = recover(
        &fixture.profile("alice-2"),
        device(&alice_secret, "Alice's new Mac"),
        None,
    )
    .unwrap();
    alice.sync().unwrap();
    let entries = alice.profile().folders[&folder].entries.clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].members, [alice_id, bob_id]);
    alice.sync().unwrap();
    assert_eq!(alice.profile().folders[&folder].entries, entries);
    bob.add(Some("Old"), overview, details).unwrap();
    assert_eq!(bob.profile().folders[&folder].entries, entries);
}

#[test]
fn a_lying_server_cant_turn_escrow_on() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let bob_public = AccountKeys::derive(&bob_secret).public();
    let (overview, details) = login("Bank", "bank-pw");
    bob.add(None, overview, details).unwrap();
    let folder = bob.create_folder("Personal").unwrap();
    assert!(!bob.whoami().escrow);

    // Bob never agreed to escrow and never recovered. The server makes it look as if he
    // just had: a personal key of its own choosing as his earlier one, a folder of his
    // "back from escrow" under it, and escrow marked as wanted.
    let servers = AccountKeys::derive(&AccountSecret::generate());
    let earlier_key = servers.wrap_personal_key_for(&bob_public, bob_id).unwrap();
    let from_escrow =
        keystead_core::keys::FolderKey::generate().seal_for_escrow(&servers, folder, 0, bob_id);
    let json = |value: &dyn erased::Json| value.json().replace('\'', "\'\'");
    fixture.lie(&format!(
        "UPDATE users SET escrow_on = 1, recovered_key = '{}' WHERE id = {bob_id};
         UPDATE members SET pending = 1 WHERE user_id = {bob_id} AND folder_id = '{folder}';
         DELETE FROM access WHERE user_id = {bob_id} AND folder_id = '{folder}';
         INSERT INTO folder_escrow (user_id, folder_id, generation, sealed)
             VALUES ({bob_id}, '{folder}', 0, '{}')",
        json(&earlier_key),
        json(&from_escrow),
    ));
    bob.sync().unwrap();
    bob.sync().unwrap();

    // His app doesn't agree to escrow on the server's say: his personal key stays his.
    assert!(!bob.whoami().escrow);
    alice.sync().unwrap();
    let row = alice
        .users()
        .unwrap()
        .into_iter()
        .find(|row| row.user_id == bob_id)
        .unwrap();
    assert!(!row.escrow);
}

/// Anything serde can write, as JSON text, for `Fixture::lie`.
mod erased {
    pub trait Json {
        fn json(&self) -> String;
    }

    impl<T: serde::Serialize> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).unwrap()
        }
    }
}

/// A folder too big for one answer: each login has long notes, 12 MB in all.
fn big_folder(alice: &mut Vault, name: &str) -> usize {
    alice.create_folder(name).unwrap();
    let count = 7;
    for index in 0..count {
        let (overview, mut details) = login(&format!("Login {index}"), "pw");
        details.notes = "n".repeat(1_300_000);
        alice.add(Some(name), overview, details).unwrap();
    }
    count
}

#[test]
fn a_folder_of_any_size_reaches_someone_it_is_shared_with_and_a_new_device() {
    use keystead_core::api::{SyncEntry, SyncPage};

    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let count = big_folder(&mut alice, "Archive");
    let bob_id = bob.whoami().user_id;
    alice.share_folder("Archive", bob_id, Role::View).unwrap();
    let all_there = |vault: &Vault| {
        assert_eq!(vault.list().unwrap().len(), count);
        let last = vault.find_item("Login 6", Some("Archive")).unwrap();
        assert_eq!(vault.open_item(last).unwrap().1.notes.len(), 1_300_000);
    };

    // Shared with Bob, it arrives in parts, and all of it is there.
    bob.sync().unwrap();
    all_there(&bob);

    // A new device of Alice's, who made the folder and then filled it, gets its logins as
    // changes, in pages no bigger than the folder's parts.
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let mut alice_new = recover(
        &fixture.profile("alice-new"),
        new_device(&fixture, &alice_secret, DeviceId::random(), signer),
        None,
    )
    .unwrap();
    alice_new.sync().unwrap();
    all_there(&alice_new);

    // A new device of Bob's starts from nothing. An app from before 0.17.0 doesn't ask
    // for parts and is sent the folder whole, as a server from before 0.17.0 sends it to
    // anyone: more than those apps could read, and read here.
    let device_id = DeviceId::random();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let mut bob_new = recover(
        &fixture.profile("bob-new"),
        new_device(&fixture, &bob_secret, device_id, signer.clone()),
        Some(&alice.whoami().fingerprint),
    )
    .unwrap();
    let mut client = Client::new(&fixture.url);
    client.sign_in(device_id, signer.as_ref()).unwrap();
    let mut cursor = 0;
    let mut whole = 0;
    loop {
        let query = [("cursor", cursor.to_string())];
        let page: SyncPage = client.get("/v1/sync", &query).unwrap();
        assert_eq!(page.resume, None);
        for entry in &page.entries {
            if let SyncEntry::Joined { items, .. } = entry {
                whole = whole.max(items.len());
            }
        }
        cursor = page.cursor;
        if !page.more {
            break;
        }
    }
    assert_eq!(whole, count);
    bob_new.sync().unwrap();
    all_there(&bob_new);
}

/// Someone a login in a folder is shared with directly, outside the folder, goes by the
/// folder's signed entries too, as its members do: the first they're shown, then only what
/// goes on from them.
#[test]
fn someone_outside_a_folder_goes_by_its_signed_roles_too() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    let folder = alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    // Bob isn't in the folder: the login is shared with him directly, to view.
    alice.share_item(aws, bob_id, Role::View).unwrap();
    carol.sync().unwrap();
    bob.sync().unwrap();
    let password = |vault: &Vault| vault.open_item(aws).unwrap().1.password.clone();
    assert!(!bob.profile().folders.contains_key(&folder));
    assert_eq!(
        bob.profile().outside_folders[&folder],
        alice.profile().folders[&folder].entries
    );

    // The server says Carol, a viewer there, may edit, and takes her change: Bob's app
    // doesn't, as Alice's doesn't.
    let shared = alice.profile().items[&aws].clone();
    fixture.lie(&format!(
        "UPDATE members SET role = 'edit' WHERE user_id = {carol_id}"
    ));
    carol.sync().unwrap();
    assert!(matches!(
        carol.edit(aws, "changed by a viewer").unwrap(),
        EditOutcome::Saved { .. }
    ));
    assert_eq!(bob.sync().unwrap().rejected, 1);
    assert_eq!(password(&bob), "first");
    assert_eq!(alice.sync().unwrap().rejected, 1);

    // Alice makes her an editor, signed: Bob's next sync brings the entry, and her next
    // change counts for him.
    put_back(&fixture, &shared);
    alice
        .set_folder_role("Production", carol_id, Role::Edit)
        .unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.profile().outside_folders[&folder].len(), 3);
    carol.sync().unwrap();
    carol.edit(aws, "carols").unwrap();
    assert_eq!(bob.sync().unwrap().rejected, 0);
    assert_eq!(password(&bob), "carols");

    // Shown fewer of the folder's entries than he has, he keeps his own.
    fixture.lie(&format!(
        "DELETE FROM folder_entries WHERE folder_id = '{folder}' AND revision = 3"
    ));
    assert_eq!(bob.sync().unwrap().older, 1);
    assert_eq!(bob.profile().outside_folders[&folder].len(), 3);

    // Entries whose signatures don't check out aren't taken, even the first time: a Mac set
    // up from Bob's Recovery Kit, shown them with Carol's role changed, keeps none.
    fixture.lie(&format!(
        "UPDATE folder_entries SET body = replace(body, '\"view\"', '\"edit\"')
         WHERE folder_id = '{folder}' AND revision = 2"
    ));
    let mut kit = recover(
        &fixture.profile("bob-kit"),
        new_device(
            &fixture,
            &bob_secret,
            DeviceId::random(),
            Arc::new(SoftwareDeviceKey::generate()),
        ),
        Some(&alice.whoami().owner_fingerprint),
    )
    .unwrap();
    kit.sync().unwrap();
    assert!(!kit.profile().outside_folders.contains_key(&folder));
}

/// A Mac added from another starts from that one's entries of a folder it sees from
/// outside: a server that then shows it others can't make it take them, even ones that
/// check out.
#[test]
fn a_device_added_from_another_keeps_to_its_entries_of_a_folder_seen_from_outside() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    let folder = alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", carol_id, Role::View)
        .unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice.share_item(aws, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    let entries = bob.profile().outside_folders[&folder].clone();
    assert_eq!(entries.len(), 2);

    // The server swaps the folder's second entry for another Alice signed, making Carol an
    // editor: one that checks out, but not the one Bob's Mac has.
    let mut swapped = entries[1].clone();
    swapped.put_member(carol_id, Role::Edit);
    swapped.sign(alice_id, &AccountKeys::derive(&alice_secret));
    assert_ne!(swapped.signature_digest(), entries[1].signature_digest());
    fixture.lie(&format!(
        "UPDATE folder_entries SET body = '{}' WHERE folder_id = '{folder}' AND revision = 2",
        serde_json::to_string(&swapped).unwrap()
    ));
    assert_eq!(bob.sync().unwrap().older, 1);
    assert_eq!(bob.profile().outside_folders[&folder], entries);

    // Nor does a Mac added from his take it.
    let mut laptop = add_from(&fixture, &mut bob, &bob_secret, "bob-laptop", || {});
    assert_eq!(laptop.sync().unwrap().older, 1);
    assert!(!laptop.profile().outside_folders.contains_key(&folder));

    // Shown the real ones again, it takes them.
    fixture.lie(&format!(
        "UPDATE folder_entries SET body = '{}' WHERE folder_id = '{folder}' AND revision = 2",
        serde_json::to_string(&entries[1]).unwrap()
    ));
    laptop.sync().unwrap();
    assert_eq!(laptop.profile().outside_folders[&folder], entries);
}

/// What each person may do in a folder is signed with who is in it, and apps go by that:
/// a server that says a viewer may edit, or manage, changes nothing for anyone else.
#[test]
fn a_lying_server_cant_raise_someones_role_in_a_folder() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        alice_secret,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let folder = alice.create_folder("Production").unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    let password = |vault: &Vault| vault.open_item(aws).unwrap().1.password.clone();

    // The folder's entries say who may do what, from the first.
    let entries = alice.profile().folders[&folder].entries.clone();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].member_role(alice_id), Some(Role::Manage));
    assert_eq!(entries[1].member_role(bob_id), Some(Role::View));
    bob.sync().unwrap();
    assert_eq!(bob.profile().folders[&folder].entries, entries);

    // The server says Bob may edit, and takes his change. Alice's app doesn't: her copy
    // stays, and the sync says something was turned away.
    fixture.lie(&format!(
        "UPDATE members SET role = 'edit' WHERE user_id = {bob_id}"
    ));
    bob.sync().unwrap();
    assert!(matches!(
        bob.edit(aws, "changed by a viewer").unwrap(),
        EditOutcome::Saved { .. }
    ));
    let summary = alice.sync().unwrap();
    assert_eq!(summary.rejected, 1);
    assert_eq!(password(&alice), "first");
    // Nor does a new device of hers, which has only the folder's entries to go by: it
    // has no earlier copy, so the login is missing there, not replaced.
    let mut alice_new = recover(
        &fixture.profile("alice-new"),
        new_device(
            &fixture,
            &alice_secret,
            DeviceId::random(),
            Arc::new(SoftwareDeviceKey::generate()),
        ),
        None,
    )
    .unwrap();
    assert_eq!(alice_new.sync().unwrap().rejected, 1);
    assert!(alice_new.list().unwrap().is_empty());

    // The server says Bob manages it. His own app won't sign for a folder whose entries
    // don't make him a manager, and if it did nobody's app would take it.
    fixture.lie(&format!(
        "UPDATE members SET role = 'manage' WHERE user_id = {bob_id}"
    ));
    bob.sync().unwrap();
    let error = bob
        .share_folder("Production", carol_identity.user_id, Role::Edit)
        .err()
        .unwrap();
    assert!(
        format!("{error:#}").contains("signed roles don't make you one of its managers"),
        "{error:#}"
    );

    // Alice makes him an editor, which she signs. Now his changes count, for her and for
    // Carol, who joins afterwards and has seen none of this.
    alice
        .set_folder_role("Production", bob_id, Role::Edit)
        .unwrap();
    let latest = alice.profile().folders[&folder]
        .entries
        .last()
        .cloned()
        .unwrap();
    assert_eq!(latest.member_role(bob_id), Some(Role::Edit));
    assert_eq!(latest.signer, alice_id);
    bob.sync().unwrap();
    assert!(matches!(
        bob.edit(aws, "changed by an editor").unwrap(),
        EditOutcome::Saved { .. }
    ));
    assert_eq!(alice.sync().unwrap().rejected, 0);
    assert_eq!(password(&alice), "changed by an editor");
    alice
        .share_folder("Production", carol_identity.user_id, Role::View)
        .unwrap();
    assert_eq!(carol.sync().unwrap().rejected, 0);
    assert_eq!(password(&carol), "changed by an editor");
}

/// Removing a folder's only manager from the team: the owner, who isn't in the folder,
/// signs someone else in as its manager, and that person gives it a new key.
#[test]
fn the_owner_signs_in_a_new_manager_when_a_folders_only_one_leaves_the_team() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let carol_id = carol_identity.user_id;

    let folder = bob.create_folder("Billing").unwrap();
    let (overview, details) = login("Bank", "pw");
    bob.add(Some("Billing"), overview, details).unwrap();
    bob.share_folder("Billing", carol_id, Role::View).unwrap();
    carol.sync().unwrap();

    alice.remove_user(bob_id).unwrap();
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rekey_problems, Vec::<String>::new());
    assert_eq!(summary.rekeyed, 1);
    let record = &carol.profile().folders[&folder];
    assert_eq!(record.generation, 1);
    let [.., promoted, rekeyed] = &record.entries[..] else {
        panic!("{:?}", record.entries);
    };
    // The owner changed Carol's role and nothing else; Carol dropped Bob with the new key.
    assert_eq!(promoted.signer, alice_id);
    assert_eq!(promoted.members, [bob_id, carol_id]);
    assert_eq!(promoted.member_role(carol_id), Some(Role::Manage));
    assert_eq!(rekeyed.signer, carol_id);
    assert_eq!(rekeyed.members, [carol_id]);
    let members = carol.folder_members("Billing").unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].role, Role::Manage);
    // And she can use it as its manager.
    let (overview, details) = login("Card", "pw");
    carol.add(Some("Billing"), overview, details).unwrap();
    carol.share_folder("Billing", alice_id, Role::View).unwrap();
    alice.sync().unwrap();
    assert_eq!(alice.list().unwrap().len(), 2);
}

/// A folder signed for by apps before 0.17.0 has entries without roles. A manager's next
/// sync signs its roles, as the server lists them, changing nothing else.
#[test]
fn a_folder_from_before_signed_roles_gets_them_from_a_manager() {
    use keystead_core::folders::FolderEntry;

    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let folder = alice.create_folder("Old").unwrap();
    alice.share_folder("Old", bob_id, Role::View).unwrap();
    // As a 0.16.0 app left it: one entry, naming both, without roles.
    let keys = AccountKeys::derive(&alice_secret);
    let key = alice
        .profile()
        .folder_key(&keys, &GroupKeyring::default(), folder)
        .unwrap();
    let mut old = FolderEntry::first(folder, 0, &key, vec![alice_id, bob_id], Vec::new());
    old.sign(alice_id, &keys);
    fixture.lie(&format!(
        "DELETE FROM folder_entries;
         INSERT INTO folder_entries (folder_id, revision, body) VALUES ('{folder}', 1, '{}')",
        serde_json::to_string(&old).unwrap()
    ));
    let fresh = |secret, name: &'static str| NewAccount {
        server: &fixture.url,
        secret,
        device_id: DeviceId::random(),
        device_name: name,
        signer: Arc::new(SoftwareDeviceKey::generate()),
    };
    drop(alice);
    let mut alice = recover(
        &fixture.profile("alice-2"),
        fresh(&alice_secret, "Alice's new Mac"),
        None,
    )
    .unwrap();

    alice.sync().unwrap();
    let entries = alice.profile().folders[&folder].entries.clone();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], old);
    assert_eq!(entries[1].members, old.members);
    assert_eq!(entries[1].member_role(alice_id), Some(Role::Manage));
    assert_eq!(entries[1].member_role(bob_id), Some(Role::View));
    alice.sync().unwrap();
    assert_eq!(alice.profile().folders[&folder].entries, entries);
    // From then on changes carry roles.
    alice.set_folder_role("Old", bob_id, Role::Edit).unwrap();
    let latest = alice.profile().folders[&folder]
        .entries
        .last()
        .cloned()
        .unwrap();
    assert_eq!(
        (latest.revision, latest.member_role(bob_id)),
        (3, Some(Role::Edit))
    );
    let _ = bob.sync();
}

/// In a folder with signed roles a login opens with the folder's key only. Someone outside
/// the folder, with a server that puts their version in a login's place, can make out a
/// copy of their own key to each member, but not one sealed with the folder's key: the
/// login then doesn't open, instead of showing what they wrote.
#[test]
fn a_login_put_in_a_folder_by_someone_outside_it_doesnt_open() {
    use keystead_core::items::{ItemKeys, PersonKey};
    use keystead_core::keys::ItemKey;

    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let folder = alice.create_folder("Production").unwrap();
    let (overview, details) = login("AWS root", "real");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    let current = alice.profile().items[&aws].clone();

    // Bob, approved but not in the folder, writes version 2 under a key of his own. He
    // keeps the folder's copy of the real key, which he can't open or replace, and makes
    // out his key to Alice directly.
    let key = ItemKey::generate();
    let alice_public = AccountKeys::derive(&alice_secret).public();
    let keys = ItemKeys {
        folder: current.keys.folder.clone(),
        people: vec![PersonKey {
            user_id: alice_id,
            wrapped_key: alice_public.wrap_item_key(&key, aws).unwrap(),
        }],
        ..ItemKeys::default()
    };
    let at = ItemVersion {
        id: aws,
        folder_id: Some(folder),
        owner: None,
        version: 2,
        author: bob_id,
    };
    let (overview, details) = login("AWS root", "bob's");
    let bob_keys = AccountKeys::derive(&bob_secret);
    let forged = EncryptedItem::seal(at, &key, keys, &bob_keys, &overview, &details).unwrap();
    fixture.lie(&format!(
        "UPDATE feed_counter SET last_seq = last_seq + 1;
         UPDATE items SET version = 2, seq = (SELECT last_seq FROM feed_counter), body = '{}'
         WHERE id = '{aws}'",
        serde_json::to_string(&forged).unwrap()
    ));

    // Her app takes the folder's copy, which holds the real key, and that key doesn't
    // open what Bob wrote. It never tries the copy made out to her.
    alice.sync().unwrap();
    assert_eq!(alice.profile().items[&aws].version, 2);
    assert!(alice.open_item(aws).is_err());
}

/// Puts an older signed version of a login back on the server as its current one, with
/// the history it had then, as a server restored from a backup has it, or one that keeps
/// newer versions back.
/// A login shared directly has signed roles too. A server that lies can't have a viewer's
/// change taken as if they could edit, nor change a role without the next signed entry.
#[test]
fn a_viewer_of_a_login_shared_directly_cant_have_a_change_taken() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        bob_signer,
        ..
    } = team(&fixture);
    let (bob_id, carol_identity) = (bob.whoami().user_id, carol.whoami());
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    let password = |vault: &Vault, item| vault.open_item(item).unwrap().1.password.clone();

    // Alice's own login, shared with Bob to view and Carol to edit: signed, each time.
    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::View).unwrap();
    alice.share_item(bank, carol_id, Role::Edit).unwrap();
    assert_eq!(alice.profile().item_entries[&bank].len(), 2);
    bob.sync().unwrap();
    carol.sync().unwrap();
    assert_eq!(bob.profile().item_entries[&bank].len(), 2);

    // The server makes Bob an editor, and takes his change. Nobody else's app does.
    let shared = alice.profile().items[&bank].clone();
    fixture.lie(&format!(
        "UPDATE item_access SET role = 'edit' WHERE item_id = '{bank}' AND user_id = {bob_id}"
    ));
    bob.edit(bank, "bobs").unwrap();
    assert_eq!(alice.sync().unwrap().rejected, 1);
    assert_eq!(carol.sync().unwrap().rejected, 1);
    assert_eq!(password(&alice, bank), "first");

    // With that version gone again, Carol's change, as an editor, counts.
    put_back(&fixture, &shared);
    carol.edit(bank, "carols").unwrap();
    assert_eq!(alice.sync().unwrap().rejected, 0);
    assert_eq!(password(&alice, bank), "carols");

    // Alice makes Bob an editor, signed: his next change counts.
    alice.set_item_role(bank, bob_id, Role::Edit).unwrap();
    assert_eq!(alice.profile().item_entries[&bank].len(), 3);
    bob.edit(bank, "bobs again").unwrap();
    assert_eq!(alice.sync().unwrap().rejected, 0);
    assert_eq!(password(&alice, bank), "bobs again");

    // A role changed without its entry, as by an app before 0.32.0, is refused.
    let mut as_bob = Client::new(&fixture.url);
    as_bob
        .sign_in(bob.profile().device_id, bob_signer.as_ref())
        .unwrap();
    fixture.lie(&format!(
        "UPDATE item_access SET role = 'manage' WHERE item_id = '{bank}' AND user_id = {bob_id}"
    ));
    let unsigned = RoleRequest {
        role: Role::View,
        entry: None,
        item_entry: None,
    };
    let path = format!("/v1/items/{bank}/people/{carol_id}");
    assert!(as_bob.put::<_, ()>(&path, &unsigned).is_err());
}

/// An action that syncs first doesn't sync again right after a sync, as when the app has
/// just synced with the vault free; after anything that asks the server or changes the
/// vault, it does.
#[test]
fn an_action_right_after_a_sync_takes_it_as_its_own() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let syncs = || fixture.syncs.load(Ordering::Relaxed);
    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();

    alice.sync().unwrap();
    let before = syncs();
    alice.edit(bank, "second").unwrap();
    assert_eq!(syncs(), before);

    // The edit changed the vault since: the next action syncs.
    alice.edit(bank, "third").unwrap();
    assert!(syncs() > before);
    assert_eq!(alice.open_item(bank).unwrap().1.password, "third");

    // So does it after a request that changed nothing here, such as an invitation.
    alice.sync().unwrap();
    alice.invite("Dave").unwrap();
    let before = syncs();
    alice.edit(bank, "fourth").unwrap();
    assert!(syncs() > before);
}

/// A login's new entry comes with the next sync of everyone it's shared with, also when
/// their own role stays the same: the roles' tag, which leaves out roles a device has,
/// covers the entries too.
#[test]
fn a_new_entry_comes_with_the_next_sync_when_your_role_stays_the_same() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let (bob_id, carol_identity) = (bob.whoami().user_id, carol.whoami());
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();

    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.profile().item_entries[&bank].len(), 1);

    alice
        .share_item(bank, carol_identity.user_id, Role::Edit)
        .unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.profile().item_entries[&bank].len(), 2);
}

/// A login shared before the server kept signed roles for it gets them from its owner's
/// app, once the server does; then the lie above doesn't work on it either.
#[test]
fn a_login_shared_before_signed_roles_gets_them_from_its_owner() {
    let fixture = Fixture::start();
    fixture.before_item_roles.store(true, Ordering::Relaxed);
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let (overview, details) = login("Bank", "first");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::View).unwrap();
    assert!(!alice.profile().item_entries.contains_key(&bank));

    // The server is updated, and Alice opens Keystead again: it signs for the login.
    fixture.before_item_roles.store(false, Ordering::Relaxed);
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &alice_secret, alice_signer).unwrap();
    alice.sync().unwrap();
    let entries = &alice.profile().item_entries[&bank];
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].member_role(bob_id), Some(Role::View));

    fixture.lie(&format!(
        "UPDATE item_access SET role = 'edit' WHERE item_id = '{bank}' AND user_id = {bob_id}"
    ));
    bob.edit(bank, "bobs").unwrap();
    assert_eq!(alice.sync().unwrap().rejected, 1);
    assert_eq!(alice.open_item(bank).unwrap().1.password, "first");
}

/// A login moved out of a folder becomes its mover's own: its entries trace back to the
/// folder's managers, who don't manage it now. The mover's app signs for it again at once,
/// so what someone it's shared with directly to edit saves still counts.
#[test]
fn a_moved_logins_roles_are_signed_again_where_it_went() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let (bob_id, carol_identity) = (bob.whoami().user_id, carol.whoami());
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    // Alice manages Production, where Bob edits; the login in it is shared with Carol,
    // outside it, to edit.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("Router", "first");
    let router = alice.add(Some("Production"), overview, details).unwrap();
    alice.share_item(router, carol_id, Role::Edit).unwrap();
    bob.sync().unwrap();

    // Bob takes it out of the folder as his own, and signs for it at once.
    bob.move_item(router, None).unwrap();
    let entries = &bob.profile().item_entries[&router];
    assert_eq!((entries.len(), entries[1].signer), (2, bob_id));
    carol.sync().unwrap();
    carol.edit(router, "carols").unwrap();
    assert_eq!(bob.sync().unwrap().rejected, 0);
    assert_eq!(bob.open_item(router).unwrap().1.password, "carols");
}

/// Adds a device to `from`'s account from it, as the apps do, saved as `name`. `between`
/// runs once the secret is sent, before the new device asks for it.
fn add_from(
    fixture: &Fixture,
    from: &mut Vault,
    secret: &AccountSecret,
    name: &str,
    between: impl FnOnce(),
) -> Vault {
    let line = from.start_adding_device().unwrap();
    let joining = JoiningDevice::start(line, name).unwrap();
    from.send_account_to_new_device(joining.code(), secret)
        .unwrap();
    between();
    let secret = joining.poll().unwrap().expect("sent");
    joining
        .finish(
            &fixture.profile(name),
            NewAccount {
                server: &fixture.url,
                secret: &secret,
                device_id: DeviceId::random(),
                device_name: name,
                signer: Arc::new(SoftwareDeviceKey::generate()),
            },
        )
        .unwrap()
}

/// A device added from another starts where that one is, so a server can't show it what
/// the other already turns away: an older copy of a login, a removal taken back, someone's
/// keys from before they recovered, an agreement to escrow that was withdrawn. The server
/// can still leave all that out; the new device then starts with nothing, as before
/// 0.32.0.
#[test]
fn a_device_added_from_another_starts_from_what_that_one_has_seen() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        alice_secret,
        bob_secret,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    let carol_id = carol_identity.user_id;
    alice
        .approve(carol_id, &carol_identity.fingerprint)
        .unwrap();
    let removed = |vault: &Vault| {
        vault
            .known_users()
            .iter()
            .any(|user| user.user_id == carol_id && user.removed)
    };

    // Alice changes a login and removes Carol from the team. The server then puts the
    // login's first version back, and takes the removal back.
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    let first = alice.profile().items[&aws].clone();
    alice.edit(aws, "second").unwrap();
    alice.remove_user(carol_id).unwrap();
    put_back(&fixture, &first);
    fixture.lie(&format!(
        "UPDATE users SET removed_at = NULL, removal = NULL, removal_signed = NULL
         WHERE id = {carol_id}"
    ));

    // Dave recovers with Alice's help, so the keys he has now are his second. The server
    // then shows his first ones again, which Alice approved too, back then.
    let dave = invited(&fixture, &mut alice, "Dave", true);
    alice.sync().unwrap();
    assert!(alice.profile().trusted_entry(dave).is_some());
    let first_keys = fixture.read(&format!(
        "SELECT hex(encryption_key) || ',' || hex(signing_key) || ',' || hex(approval)
         FROM users WHERE id = {dave}"
    ));
    approve_new_device(&fixture, &mut alice, dave);
    alice.sync().unwrap();
    assert_eq!(alice.profile().key_revisions.get(&dave), Some(&1));
    let [encryption, signing, approval] = first_keys.split(',').collect::<Vec<_>>()[..] else {
        panic!("three columns");
    };
    fixture.lie(&format!(
        "UPDATE users SET encryption_key = x'{encryption}', signing_key = x'{signing}',
                          approval = x'{approval}', revision = 0
         WHERE id = {dave}"
    ));
    let daves_keys = |vault: &Vault| {
        vault
            .profile()
            .trusted_entry(dave)
            .map(|entry| entry.revision)
    };

    // A server that leaves out what Alice's Mac had seen gets its way with a laptop added
    // from it: the laptop takes the first version as current, and Carol as on the team.
    let mut laptop = add_from(&fixture, &mut alice, &alice_secret, "alice-laptop", || {
        fixture.lie("UPDATE device_transfers SET handover = NULL")
    });
    assert_eq!(laptop.sync().unwrap().older, 0);
    assert_eq!(laptop.open_item(aws).unwrap().1.password, "first");
    assert!(!removed(&laptop));
    assert_eq!(daves_keys(&laptop), Some(0));

    // Passed on, it can't. The next device turns the first version away, keeps Carol
    // removed, and doesn't take Dave's first keys.
    let mut mini = add_from(&fixture, &mut alice, &alice_secret, "alice-mini", || {});
    assert_eq!(mini.profile().key_revisions, alice.profile().key_revisions);
    for folder_id in alice.profile().folders.keys() {
        assert!(mini.profile().folder_pins.contains_key(folder_id));
    }
    assert_eq!(mini.sync().unwrap().older, 1);
    assert!(mini.open_item(aws).is_err());
    assert!(removed(&mini));
    assert_eq!(daves_keys(&mini), None);
    // Alice's next change goes past what anyone saw, and reaches it as usual.
    alice.edit(aws, "third").unwrap();
    mini.sync().unwrap();
    assert_eq!(mini.open_item(aws).unwrap().1.password, "third");

    // Bob turns escrow on, then off, and the server shows his agreement again.
    bob.set_escrow(true).unwrap();
    bob.set_escrow(false).unwrap();
    let bob_keys = AccountKeys::derive(&bob_secret);
    let owner = AccountKeys::derive(&alice_secret).public();
    fixture.lie(&format!(
        "UPDATE users SET escrow_on = 1, escrow_consent = x'{}', escrow = '{}'
         WHERE id = {bob_id}",
        hex(&escrow_consent(&bob_keys, bob_id, (0, 1)).0),
        serde_json::to_string(&bob_keys.wrap_personal_key_for(&owner, bob_id).unwrap()).unwrap()
    ));
    // A device he adds from his Mac keeps it off; one the server kept that from doesn't.
    let kept = add_from(&fixture, &mut bob, &bob_secret, "bob-laptop", || {});
    assert!(!kept.whoami().escrow);
    let left_out = add_from(&fixture, &mut bob, &bob_secret, "bob-mini", || {
        fixture.lie("UPDATE device_transfers SET handover = NULL")
    });
    assert!(left_out.whoami().escrow);
}

/// Each device keeps a copy of what it has seen on the server, sealed and signed by its
/// account, so a Mac set up from the Recovery Kit, with no device to start from, still
/// turns away an older copy of a login the server hands back. A server can hold the copies
/// back: that Mac then starts with nothing, as before 0.33.0. Other accounts don't get them.
#[test]
fn a_mac_set_up_from_the_recovery_kit_starts_from_what_the_accounts_devices_kept() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        alice_secret,
        alice_signer,
        bob_signer,
        ..
    } = team(&fixture);
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(None, overview, details).unwrap();
    let first = alice.profile().items[&aws].clone();
    alice.edit(aws, "second").unwrap();
    // A copy is kept at most once an hour, and again each time the app opens the vault.
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &alice_secret, alice_signer).unwrap();
    alice.sync().unwrap();
    let kept = fixture.read("SELECT CAST(COUNT(*) AS TEXT) FROM seen_copies");
    assert_eq!(kept, "1", "Alice's");
    // Bob's devices get only their own account's copies: none.
    let mut as_bob = Client::new(&fixture.url);
    as_bob
        .sign_in(bob.profile().device_id, bob_signer.as_ref())
        .unwrap();
    let copies: keystead_core::api::SeenCopies = as_bob.get("/v1/devices/seen", &[]).unwrap();
    assert!(copies.copies.is_empty());
    put_back(&fixture, &first);
    let from_kit = |name: &str| {
        recover(
            &fixture.profile(name),
            NewAccount {
                server: &fixture.url,
                secret: &alice_secret,
                device_id: DeviceId::random(),
                device_name: name,
                signer: Arc::new(SoftwareDeviceKey::generate()),
            },
            None,
        )
        .unwrap()
    };

    // From the copy: the older version is turned away.
    let mut kit = from_kit("alice-kit");
    assert_eq!(kit.profile().seen.items.get(&aws), Some(&2));
    assert_eq!(kit.sync().unwrap().older, 1);
    assert!(kit.open_item(aws).is_err());

    // Held back: the next Mac takes the older version as current.
    fixture.lie("DELETE FROM seen_copies");
    let mut held_back = from_kit("alice-kit-2");
    assert_eq!(held_back.sync().unwrap().older, 0);
    assert_eq!(held_back.open_item(aws).unwrap().1.password, "first");
}

fn put_back(fixture: &Fixture, older: &EncryptedItem) {
    fixture.lie(&format!(
        "UPDATE feed_counter SET last_seq = last_seq + 1;
         UPDATE items SET version = {version}, seq = (SELECT last_seq FROM feed_counter),
                body = '{body}'
         WHERE id = '{id}';
         DELETE FROM item_history WHERE item_id = '{id}' AND version >= {version}",
        version = older.version,
        body = serde_json::to_string(older).unwrap(),
        id = older.id
    ));
}

/// Every copy the server hands out is signed, but so is an older one. A device keeps the
/// newest it has seen of a login, in a folder or not, also after losing it, and of each
/// group; and saving over a server that has gone back puts the edit past what anyone saw.
#[test]
fn a_server_cant_hand_back_older_copies_as_current_ones() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let password = |vault: &Vault, item| vault.open_item(item).unwrap().1.password.clone();

    // A login in a folder Bob can edit: version 1, then 2.
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    let first = alice.profile().items[&aws].clone();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice.edit(aws, "second").unwrap();
    bob.sync().unwrap();
    assert_eq!(password(&bob, aws), "second");

    // The server puts version 1 back. Bob keeps version 2, and is told.
    put_back(&fixture, &first);
    let summary = bob.sync().unwrap();
    assert_eq!((summary.older, summary.rejected), (1, 0));
    assert_eq!(password(&bob, aws), "second");

    // Bob changes it: his edit goes on top of the server's copy, as version 3, past what
    // anyone saw, and reaches Alice, who had version 2.
    assert!(matches!(
        bob.edit(aws, "third").unwrap(),
        EditOutcome::Saved { version: 3 }
    ));
    assert_eq!(alice.sync().unwrap().older, 0);
    assert_eq!(password(&alice, aws), "third");

    // Alice's own login, shared with Bob directly, then not: Bob drops it, and remembers
    // how far he had seen it. The server can't hand him an older version as if it were
    // shared with him again.
    let (overview, details) = login("Bank", "pw");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::View).unwrap();
    let shared = alice.profile().items[&bank].clone();
    alice.edit(bank, "pw2").unwrap();
    bob.sync().unwrap();
    assert_eq!(password(&bob, bank), "pw2");
    alice.unshare_item(bank, bob_id).unwrap();
    bob.sync().unwrap();
    assert!(bob.open_item(bank).is_err());
    put_back(&fixture, &shared);
    fixture.lie(&format!(
        "INSERT INTO item_reach (user_id, item_id) VALUES ({bob_id}, '{bank}');
         INSERT INTO item_access (user_id, item_id, role) VALUES ({bob_id}, '{bank}', 'view')"
    ));
    assert_eq!(bob.sync().unwrap().older, 1);
    assert!(bob.open_item(bank).is_err());

    // A group's entries, cut back to an earlier revision: one that still has Carol in it,
    // after she was taken out. Bob keeps the newer copy of the group.
    let ops = alice
        .create_group("Ops", &[bob_id, carol_identity.user_id])
        .unwrap();
    alice
        .remove_from_group("Ops", carol_identity.user_id)
        .unwrap();
    bob.sync().unwrap();
    let entries = |vault: &Vault| {
        vault
            .profile()
            .team_groups
            .iter()
            .find(|info| info.entries[0].group_id == ops)
            .map(|info| info.entries.clone())
            .unwrap()
    };
    let held = entries(&bob);
    assert!(!held.last().unwrap().has_member(carol_identity.user_id));
    fixture.lie(&format!(
        "DELETE FROM group_entries WHERE group_id = '{ops}'
           AND revision = (SELECT MAX(revision) FROM group_entries WHERE group_id = '{ops}')"
    ));
    assert_eq!(bob.sync().unwrap().older, 1);
    assert_eq!(entries(&bob), held);

    // Bob, taken out of the folder, remembers how far he had seen it and its logins.
    alice.remove_from_folder("Production", bob_id).unwrap();
    bob.sync().unwrap();
    assert!(bob.profile().folders.is_empty());
    let seen = &bob.profile().seen;
    assert_eq!(seen.items.get(&aws), Some(&3));
    assert!(seen.folders.values().any(|&(_, revision)| revision >= 2));
}

/// After a server goes back, as when restored from a backup, devices follow its change
/// numbers down and say so. Its new changes are numbered from the clock, so they come
/// after anything a device saw before, also on a device that hasn't synced since.
#[test]
fn devices_get_what_changes_on_a_server_that_went_back() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();
    alice.sync().unwrap();
    let before = alice.profile().cursor;

    // Back to an earlier point. Bob's next sync follows it down; then he saves.
    fixture.lie("UPDATE feed_counter SET last_seq = 3");
    let summary = bob.sync().unwrap();
    assert!(summary.server_went_back);
    assert_eq!(bob.profile().cursor, 3);
    bob.edit(aws, "second").unwrap();

    // Alice hasn't synced since. Bob's change comes after her cursor, and reaches her.
    let summary = alice.sync().unwrap();
    assert!(alice.profile().cursor > before);
    assert!(!summary.server_went_back);
    assert_eq!(alice.open_item(aws).unwrap().1.password, "second");
}

/// Turning escrow off is the person's last word on it: their app doesn't take the server
/// showing their earlier agreement again, as a server working with the owner could, to
/// have the keys of folders made since put in escrow. Turning it on again later counts.
/// And the server itself refuses an agreement that doesn't go past the last one, as from
/// someone with a copied session.
#[test]
fn an_agreement_to_escrow_that_was_withdrawn_cant_turn_it_back_on() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        bob_secret,
        bob_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let bob_keys = AccountKeys::derive(&bob_secret);
    let owner = AccountKeys::derive(&alice_secret).public();
    let escrowed = |fixture: &Fixture, folder: keystead_core::ids::FolderId| {
        // Whether the server holds a copy of the folder's key for escrow.
        let path = fixture.root.join("server.sqlite");
        fixture._runtime.block_on(async {
            let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
            let pool = sqlx::SqlitePool::connect_with(options).await.unwrap();
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM folder_escrow WHERE user_id = ? AND folder_id = ?",
            )
            .bind(bob_id.0)
            .bind(folder.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
            pool.close().await;
            count > 0
        })
    };

    // On, as the first numbered agreement; a folder of his goes in escrow.
    bob.set_escrow(true).unwrap();
    assert!(bob.whoami().escrow);
    let first = bob.create_folder("Personal").unwrap();
    bob.sync().unwrap();
    assert!(escrowed(&fixture, first));

    // Off. The server then shows the agreement again, as it was.
    bob.set_escrow(false).unwrap();
    assert!(!bob.whoami().escrow);
    let replayed = escrow_consent(&bob_keys, bob_id, (0, 1));
    let wrapped = bob_keys.wrap_personal_key_for(&owner, bob_id).unwrap();
    fixture.lie(&format!(
        "UPDATE users SET escrow_on = 1, escrow_consent = x'{}', escrow = '{}'
         WHERE id = {bob_id}",
        replayed
            .0
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        serde_json::to_string(&wrapped).unwrap()
    ));
    bob.sync().unwrap();
    // The owner's app is shown it; Bob's own doesn't go by it, and puts nothing more in
    // escrow: not a folder made now.
    alice.sync().unwrap();
    let second = bob.create_folder("Diary").unwrap();
    bob.sync().unwrap();
    bob.sync().unwrap();
    assert!(!bob.whoami().escrow);
    assert!(!escrowed(&fixture, second));

    // The server refuses the old agreement, sent again as from a copied session; and one
    // without a number, as from an app before 0.18.0.
    let mut as_bob = Client::new(&fixture.url);
    as_bob
        .sign_in(bob.profile().device_id, bob_signer.as_ref())
        .unwrap();
    let again = EscrowRequest {
        wrapped_key: wrapped.clone(),
        consent: replayed,
        sequence: 1,
    };
    assert!(as_bob.put::<_, ()>("/v1/escrow", &again).is_err());
    let unnumbered = EscrowRequest {
        wrapped_key: wrapped,
        consent: escrow_consent(&bob_keys, bob_id, (0, 0)),
        sequence: 0,
    };
    assert!(as_bob.put::<_, ()>("/v1/escrow", &unnumbered).is_err());

    // Bob turns it on again: a later agreement, which counts, and the folder goes in.
    bob.set_escrow(true).unwrap();
    assert!(bob.whoami().escrow);
    let latest = bob
        .profile()
        .directory
        .iter()
        .find(|entry| entry.user_id == bob_id)
        .unwrap()
        .escrow_sequence;
    assert_eq!(latest, 2);
    bob.sync().unwrap();
    assert!(escrowed(&fixture, second));
}

/// Someone invited by `owner` joins: with the key on the invite line, or as with a line
/// from before 0.18.0, without it.
fn invited(fixture: &Fixture, owner: &mut Vault, name: &str, with_key: bool) -> UserId {
    let invite = owner.invite(name).unwrap();
    assert!(
        invite.key.is_some(),
        "a 0.18.0 server's invites carry a key"
    );
    let vault = join(
        &fixture.profile(name),
        NewAccount {
            server: &invite.server,
            secret: &AccountSecret::generate(),
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        &invite.token,
        &invite.owner_fingerprint,
        invite.key.as_deref().filter(|_| with_key),
    )
    .unwrap();
    vault.whoami().user_id
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_owners_app_approves_whoever_joins_with_their_invites_key() {
    let fixture = Fixture::start();
    let mut alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &AccountSecret::generate(),
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let row = |alice: &Vault, user: UserId| {
        alice
            .known_users()
            .into_iter()
            .find(|row| row.user_id == user)
            .unwrap()
    };

    // A key cut short is refused before anything reaches the server, so the invite still
    // works afterwards.
    let invite = alice.invite("Sam").unwrap();
    let sam_secret = AccountSecret::generate();
    let account = || NewAccount {
        server: &invite.server,
        secret: &sam_secret,
        device_id: DeviceId::random(),
        device_name: "Test device",
        signer: Arc::new(SoftwareDeviceKey::generate()),
    };
    let key = invite.key.clone().unwrap();
    let cut = join(
        &fixture.profile("sam"),
        account(),
        &invite.token,
        &invite.owner_fingerprint,
        Some(&key[..20]),
    );
    assert!(format!("{:#}", cut.err().unwrap()).contains("cut short"));
    let mut sam_vault = join(
        &fixture.profile("sam"),
        account(),
        &invite.token,
        &invite.owner_fingerprint,
        Some(&key),
    )
    .unwrap();
    let sam = sam_vault.whoami().user_id;

    // Alice's next sync approves Sam, once, and she can share with him at once.
    assert_eq!(alice.sync().unwrap().approved, ["Sam"]);
    assert!(row(&alice, sam).approved && !row(&alice, sam).invite_mismatch);
    assert!(alice.sync().unwrap().approved.is_empty());
    alice.create_folder("Ops").unwrap();
    alice.share_folder("Ops", sam, Role::View).unwrap();

    // Joined without the key: Alice compares fingerprints, as before.
    let una = invited(&fixture, &mut alice, "Una", false);
    // A server that swaps in keys of its own can't make the proof...
    let tom = invited(&fixture, &mut alice, "Tom", true);
    let server_keys = AccountKeys::derive(&AccountSecret::generate()).public();
    fixture.lie(&format!(
        "UPDATE users SET encryption_key = X'{}', signing_key = X'{}' WHERE id = {}",
        hex(&server_keys.encryption.0),
        hex(&server_keys.signing.0),
        tom.0
    ));
    // ...nor move it to another name...
    let vic = invited(&fixture, &mut alice, "Vic", true);
    fixture.lie(&format!(
        "UPDATE users SET name = 'Victor' WHERE id = {}",
        vic.0
    ));
    // ...nor pass one off twice, as two people.
    let wes = invited(&fixture, &mut alice, "Wes", true);
    fixture.lie(&format!(
        "INSERT INTO users (name, encryption_key, signing_key, invite_nonce, invite_proof)
         SELECT name, encryption_key, signing_key, invite_nonce, invite_proof
         FROM users WHERE id = {}",
        wes.0
    ));

    assert!(alice.sync().unwrap().approved.is_empty());
    for (user, mismatch) in [(una, false), (tom, true), (vic, true), (wes, false)] {
        let row = row(&alice, user);
        assert!(!row.approved, "{}", row.name);
        assert_eq!(row.invite_mismatch, mismatch, "{}", row.name);
    }
    // Only the owner's app approves anyone, or can tell a proof from a forged one.
    assert!(sam_vault.sync().unwrap().approved.is_empty());
    assert!(
        sam_vault
            .known_users()
            .iter()
            .all(|row| !row.invite_mismatch && row.approved == [1, sam.0].contains(&row.user_id.0))
    );
}

#[test]
fn new_accounts_and_devices_refuse_http_to_another_machine() {
    let fixture = Fixture::start();
    let secret = AccountSecret::generate();
    let account = |server| NewAccount {
        server,
        secret: &secret,
        device_id: DeviceId::random(),
        device_name: "Test device",
        signer: Arc::new(SoftwareDeviceKey::generate()),
    };
    // A documentation address, where nothing answers: a refusal that comes at once was
    // never sent.
    let far = "http://192.0.2.10:8080";
    let started = std::time::Instant::now();
    let refusals = [
        setup(
            &fixture.profile("ana"),
            account(far),
            "ABCD-EFGH-JKLM",
            "Ana",
        )
        .err(),
        join(&fixture.profile("ana"), account(far), "token", "ab12", None).err(),
        recover(&fixture.profile("ana"), account(far), None).err(),
        JoiningDevice::start(
            DeviceSetupLine::parse(&format!("{far} token --owner ab12")).unwrap(),
            "Test device",
        )
        .err(),
        claim_recovery(
            &RecoveryLine::parse(&format!("{far} token --owner ab12")).unwrap(),
            &account(far),
        )
        .err(),
    ];
    for refusal in refusals {
        let message = format!("{:#}", refusal.unwrap());
        assert!(message.contains("only to https://"), "{message}");
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert!(!fixture.profile("ana").exists());

    // A server on this computer, over http://, works as always.
    let alice = setup(
        &fixture.profile("alice"),
        account(&fixture.url),
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    assert!(alice.whoami().private_connection);
}

/// A sync that brings nothing new leaves the profile file as it was, folders, groups,
/// roles and passwords to change and all; one that brings a change writes it.
#[test]
fn a_sync_that_brings_nothing_new_writes_nothing() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice.create_group("Ops", &[bob_id]).unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    // Bob loses a login he had, so its password is one to change.
    let (overview, details) = login("Mail", "shared");
    let mail = alice.add(None, overview, details).unwrap();
    alice.share_item(mail, bob_id, Role::View).unwrap();
    alice.unshare_item(mail, bob_id).unwrap();
    alice.sync().unwrap();
    bob.sync().unwrap();
    assert_eq!(alice.to_change().unwrap().len(), 1);

    let written = || {
        std::fs::metadata(fixture.profile("alice"))
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = written();
    alice.sync().unwrap();
    alice.sync().unwrap();
    assert_eq!(written(), before, "an idle sync rewrote the profile");

    // Bob changes a password: Alice's next sync brings it, and writes it.
    bob.edit(aws, "second").unwrap();
    alice.sync().unwrap();
    assert_ne!(written(), before);
    assert_eq!(alice.open_item(aws).unwrap().1.password, "second");
}

/// A sync's fetch runs with the vault free, so an app can open logins meanwhile. If the
/// vault saves something before the sync finishes, what the fetch brought may be from
/// before that save: the sync fetches again rather than take it for an older copy.
#[test]
fn a_sync_fetches_with_the_vault_free_and_minds_saves_made_meanwhile() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    bob.sync().unwrap();

    // Bob changes it, and Alice's fetch brings his version...
    bob.edit(aws, "second").unwrap();
    let mut fetch = alice.begin_sync();
    fetch.fetch();
    // ...while she opens logins and saves a newer version herself.
    assert_eq!(alice.open_item(aws).unwrap().1.password, "first");
    alice.edit(aws, "third").unwrap();
    let summary = alice.finish_sync(fetch).unwrap();
    assert_eq!(summary.older, 0);
    assert_eq!(alice.open_item(aws).unwrap().1.password, "third");

    // With nothing saved meanwhile, what it fetched is taken in as it is.
    bob.sync().unwrap();
    bob.edit(aws, "fourth").unwrap();
    let mut fetch = alice.begin_sync();
    fetch.fetch();
    let summary = alice.finish_sync(fetch).unwrap();
    assert_eq!((summary.received, summary.older), (1, 0));
    assert_eq!(alice.open_item(aws).unwrap().1.password, "fourth");
}

/// Once a device has synced, the server tells it which lists haven't changed rather than
/// sending them again (0.19.0 and later), and each change still arrives: someone approved,
/// a new group, a new role.
#[test]
fn syncs_keep_unchanged_lists_and_still_get_each_change() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let (overview, details) = login("Bank", "pw");
    let bank = alice.add(None, overview, details).unwrap();
    alice.share_item(bank, bob_id, Role::View).unwrap();
    // The second sync sends the first one's tags, and keeps what it has.
    bob.sync().unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].role, Role::View);
    let carol_id = carol.whoami().user_id;
    let approved = |bob: &Vault| {
        bob.known_users()
            .iter()
            .any(|user| user.user_id == carol_id && user.approved)
    };
    assert!(!approved(&bob));

    let fingerprint = carol.whoami().fingerprint;
    alice.approve(carol_id, &fingerprint).unwrap();
    bob.sync().unwrap();
    assert!(approved(&bob));

    alice.create_group("Ops", &[bob_id]).unwrap();
    bob.sync().unwrap();
    let groups = bob.groups();
    assert_eq!(groups.len(), 1);
    assert!(groups[0].member);

    alice.set_item_role(bank, bob_id, Role::Edit).unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].role, Role::Edit);
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].role, Role::Edit);
}

/// An import bigger than a batch (a server on 0.19.0 or later takes 200 at a time)
/// arrives whole, for the folder's other members too, and is kept on this device.
#[test]
fn every_level_is_a_folder_after_importing_and_a_level_becomes_one_when_used() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let imported = |folder: &str, name: &str| {
        let (overview, details) = login(name, "pw");
        ImportedLogin {
            folder: Some(folder.to_owned()),
            overview,
            details,
        }
    };

    // Clients and Clients / Acme hold only folders, as Passbolt's can: they're made too.
    let logins = [
        imported("Clients / Acme / Web", "Portal"),
        imported("Clients / Beta", "Beta"),
    ];
    let plan = alice.plan_import(&logins, None).unwrap();
    let planned: Vec<(&str, bool, usize)> = plan
        .folders
        .iter()
        .map(|folder| (folder.name.as_str(), folder.new, folder.logins))
        .collect();
    assert_eq!(
        planned,
        [
            ("Clients", true, 0),
            ("Clients / Acme", true, 0),
            ("Clients / Acme / Web", true, 1),
            ("Clients / Beta", true, 1)
        ]
    );
    let summary = alice.import(&logins, None).unwrap();
    assert_eq!((summary.added, summary.folders_created), (2, 4));
    assert_eq!(
        alice.folders().unwrap(),
        [
            "Clients",
            "Clients / Acme",
            "Clients / Acme / Web",
            "Clients / Beta"
        ]
    );

    // Levels an older import left: Old and Other hold only a folder each. A login added
    // to Old, or a folder made inside Other, makes it a folder first, Alice's.
    alice.create_folder("Old / Inner").unwrap();
    alice.create_folder("Other / Inner").unwrap();
    let (overview, details) = login("Router", "pw");
    let router = alice.add(Some("Old"), overview, details).unwrap();
    alice.create_folder_inside("Other", "New", true).unwrap();
    let folders = alice.folders().unwrap();
    for name in ["Old", "Other", "Other / New"] {
        assert!(folders.contains(&name.to_owned()), "{name}: {folders:?}");
    }
    assert_eq!(alice.find_item("Router", Some("Old")).unwrap(), router);

    // To share, rename or delete one as a folder, apps make it one first; a folder stays.
    alice.create_folder("Third / Inner").unwrap();
    alice.make_folder("Third").unwrap();
    alice.make_folder("Third").unwrap();
    let thirds = alice
        .folders()
        .unwrap()
        .into_iter()
        .filter(|name| name == "Third")
        .count();
    assert_eq!(thirds, 1);

    // A name that's neither a folder nor a level stays an error.
    let (overview, details) = login("Lost", "pw");
    assert!(alice.add(Some("Nowhere"), overview, details).is_err());
    assert!(alice.create_folder_inside("Nowhere", "New", false).is_err());
    assert!(alice.make_folder("Nowhere").is_err());
}

#[test]
fn an_import_says_how_far_it_has_got_and_stops_when_asked() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let logins: Vec<ImportedLogin> = (0..120)
        .map(|index| {
            let (overview, details) = login(&format!("Login {index}"), "pw");
            ImportedLogin {
                folder: Some("Imported".to_owned()),
                overview,
                details,
            }
        })
        .collect();

    // A twentieth of 120 is under 20, so 20 at a time; stopped after the second batch.
    let mut heard = Vec::new();
    let summary = alice
        .import_reporting(&logins, None, &mut |done, total| {
            heard.push((done, total));
            done < 40
        })
        .unwrap();
    assert_eq!(heard, [(0, 120), (20, 120), (40, 120)]);
    assert!(summary.stopped);
    assert_eq!(summary.added, 40);
    assert_eq!(alice.list().unwrap().len(), 40);

    // Importing again leaves out those already here, and brings the rest.
    let mut heard = Vec::new();
    let summary = alice
        .import_reporting(&logins, None, &mut |done, _| {
            heard.push(done);
            true
        })
        .unwrap();
    assert!(!summary.stopped);
    assert_eq!((summary.added, summary.duplicates), (80, 40));
    assert_eq!(heard, [0, 20, 40, 60, 80]);
    assert_eq!(alice.list().unwrap().len(), 120);
}

#[test]
fn a_big_import_arrives_whole_in_batches() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::View)
        .unwrap();
    let logins: Vec<ImportedLogin> = (0..450)
        .map(|index| {
            let (overview, details) = login(&format!("Login {index}"), "pw");
            ImportedLogin {
                folder: (index % 2 == 0).then(|| "Production".to_owned()),
                overview,
                details,
            }
        })
        .collect();
    let summary = alice.import(&logins, None).unwrap();
    assert_eq!(summary.added, 450);
    assert_eq!(alice.list().unwrap().len(), 450);
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap().len(), 225);
    drop(alice);
    let reopened = Vault::open(&fixture.profile("alice"), &alice_secret, alice_signer).unwrap();
    assert_eq!(reopened.list().unwrap().len(), 450);
}

/// Password Health remembers each password's score for the version it was given for, and
/// scores a login again once a new version is saved. The vault can be used while the
/// passwords are scored.
#[test]
fn password_health_scores_a_login_again_when_its_password_changes() {
    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let (overview, details) = login("Mail", "password");
    let mail = alice.add(None, overview, details).unwrap();
    let now = 1_800_000_000;
    let weak = |alice: &mut Vault| {
        let mut check = alice.begin_health(now).unwrap();
        // Free meanwhile: a password opens while the check scores.
        assert!(alice.open_item(mail).is_ok());
        check.score();
        let health = alice.finish_health(check).unwrap();
        assert_eq!(health.checked, 1);
        health
            .rows
            .iter()
            .any(|row| row.item_id == mail && row.weak)
    };
    assert!(weak(&mut alice));
    assert!(weak(&mut alice));
    alice
        .edit(mail, "violet-harbour-trombone-1987-glacier")
        .unwrap();
    assert!(!weak(&mut alice));
    alice.edit(mail, "password").unwrap();
    assert!(weak(&mut alice));
}

/// Fingerprints as Keystead before 0.20.0 gave them, the first five of today's eight
/// groups, still work where someone gives one: as an invite line's owner (and so a Recovery
/// Kit's), and read out for the owner to approve. A wrong one is still refused.
#[test]
fn fingerprints_from_before_0_20_0_still_work() {
    let fixture = Fixture::start();
    let secret = AccountSecret::generate();
    let mut alice = setup(
        &fixture.profile("alice"),
        NewAccount {
            server: &fixture.url,
            secret: &secret,
            device_id: DeviceId::random(),
            device_name: "Test device",
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        &fixture.setup_code,
        "Alice",
    )
    .unwrap();
    let five_groups = |fingerprint: &str| fingerprint[..24].to_owned();
    let new_account = |secret| NewAccount {
        server: &fixture.url,
        secret,
        device_id: DeviceId::random(),
        device_name: "Test device",
        signer: Arc::new(SoftwareDeviceKey::generate()),
    };

    let invite = alice.invite("Mallory").unwrap();
    let wrong = format!("0000{}", &invite.owner_fingerprint[4..24]);
    let mallory_secret = AccountSecret::generate();
    let Err(error) = join(
        &fixture.profile("mallory"),
        new_account(&mallory_secret),
        &invite.token,
        &wrong,
        None,
    ) else {
        panic!("joined with the wrong owner fingerprint");
    };
    assert!(format!("{error:#}").contains("Don't trust"), "{error:#}");

    let invite = alice.invite("Bob").unwrap();
    assert_eq!(invite.owner_fingerprint.split('-').count(), 8);
    let bob_secret = AccountSecret::generate();
    let bob = join(
        &fixture.profile("bob"),
        new_account(&bob_secret),
        &invite.token,
        &five_groups(&invite.owner_fingerprint),
        None,
    )
    .unwrap();
    let them = bob.whoami();
    assert!(
        alice
            .approve(them.user_id, &format!("0000{}", &them.fingerprint[4..24]))
            .is_err()
    );
    alice
        .approve(them.user_id, &five_groups(&them.fingerprint))
        .unwrap();
}

/// Another device for `vault`'s account, added from it.
fn another_device(
    fixture: &Fixture,
    vault: &mut Vault,
    secret: &AccountSecret,
    name: &str,
) -> Vault {
    let line = vault.start_adding_device().unwrap();
    let joining = JoiningDevice::start(line, name).unwrap();
    vault
        .send_account_to_new_device(joining.code(), secret)
        .unwrap();
    let secret = joining.poll().unwrap().expect("sent");
    recover(
        &fixture.profile(name),
        NewAccount {
            server: &joining.line().server,
            secret: &secret,
            device_id: DeviceId::random(),
            device_name: name,
            signer: Arc::new(SoftwareDeviceKey::generate()),
        },
        Some(&joining.line().owner_fingerprint),
    )
    .unwrap()
}

#[test]
fn ignored_health_findings_follow_you_to_each_device_and_stay_here_on_an_older_server() {
    use keystead_client::SettingsSaved;
    use keystead_core::settings::HealthProblem::{Reused, Weak};

    let fixture = Fixture::start();
    let Team {
        mut alice,
        alice_secret,
        mut bob,
        ..
    } = team(&fixture);
    let mut laptop = another_device(&fixture, &mut alice, &alice_secret, "alice-laptop");
    let shared = "Hn3$wQ8z!Pc5#rT1vY6b";
    let mut add = |name: &str, password: &str| {
        let (overview, details) = login(name, password);
        alice.add(None, overview, details).unwrap()
    };
    let pin = add("Emulator PIN", "482913");
    let mail = add("Mail", shared);
    add("Billing", shared);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let rows = |vault: &mut Vault| -> Vec<(String, Vec<keystead_core::settings::HealthProblem>)> {
        vault
            .password_health(now)
            .unwrap()
            .rows
            .iter()
            .map(|row| (row.name.clone(), row.ignored.clone()))
            .collect()
    };
    let s = |text: &str| text.to_owned();

    // A six-digit PIN can't be anything but weak: Alice ignores that, and it goes last.
    assert_eq!(
        alice.ignore_health(pin, &[Weak]).unwrap(),
        SettingsSaved::Everywhere
    );
    assert_eq!(
        rows(&mut alice),
        [
            (s("Billing"), vec![]),
            (s("Mail"), vec![]),
            (s("Emulator PIN"), vec![Weak])
        ]
    );
    // Her laptop ignores it too, and Bob, whose settings are his own, has nothing ignored.
    laptop.sync().unwrap();
    assert_eq!(laptop.health_ignored(pin), [Weak].into());
    bob.sync().unwrap();
    assert!(bob.health_ignored(pin).is_empty());

    // The laptop ignores Mail's reuse; Alice's Mac, which hasn't seen that, stops ignoring
    // the PIN. Each keeps what the other did.
    assert_eq!(
        laptop.ignore_health(mail, &[Reused]).unwrap(),
        SettingsSaved::Everywhere
    );
    assert_eq!(
        alice.stop_ignoring_health(pin).unwrap(),
        SettingsSaved::Everywhere
    );
    assert!(alice.health_ignored(pin).is_empty());
    assert_eq!(alice.health_ignored(mail), [Reused].into());
    laptop.sync().unwrap();
    assert!(laptop.health_ignored(pin).is_empty());
    assert_eq!(laptop.health_ignored(mail), [Reused].into());

    // On a server before 0.24.0, ignoring works on this device only, and says so.
    fixture.before_settings.store(true, Ordering::Relaxed);
    assert_eq!(
        alice.ignore_health(pin, &[Weak]).unwrap(),
        SettingsSaved::OnlyHere
    );
    assert!(alice.password_health(now).unwrap().ignored_only_here);
    alice.sync().unwrap();
    assert_eq!(alice.health_ignored(pin), [Weak].into());
    laptop.sync().unwrap();
    assert!(laptop.health_ignored(pin).is_empty());
    // Once it's updated, the next sync saves it there, for the laptop too.
    fixture.before_settings.store(false, Ordering::Relaxed);
    alice.sync().unwrap();
    assert!(!alice.password_health(now).unwrap().ignored_only_here);
    laptop.sync().unwrap();
    assert_eq!(laptop.health_ignored(pin), [Weak].into());
    assert_eq!(laptop.health_ignored(mail), [Reused].into());

    // Kept in the profile sealed: it doesn't say what's ignored, or for which logins.
    let profile = std::fs::read_to_string(fixture.profile("alice")).unwrap();
    assert!(profile.contains(r#""settings":{"version":4,"sealed":"#));
    assert!(!profile.contains("health_ignored") && !profile.contains("weak"));
}

#[test]
fn a_websites_icon_is_fetched_from_the_site_once_and_kept_in_the_login() {
    use std::io::Cursor;

    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);

    // A website on this computer, its home page naming its icon: a 128-pixel square.
    let mut icon = image::RgbaImage::new(128, 128);
    for pixel in icon.pixels_mut() {
        *pixel = image::Rgba([20, 120, 220, 255]);
    }
    let mut png = Vec::new();
    icon.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let site = fixture._runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let png = png.clone();
        let router = axum::Router::new()
            .route(
                "/",
                axum::routing::get(|| async {
                    axum::response::Html(
                        r#"<html><head><link rel="icon" href="/static/icon.png" sizes="128x128"></head></html>"#,
                    )
                }),
            )
            .route(
                "/static/icon.png",
                axum::routing::get(move || {
                    let png = png.clone();
                    async move { ([(axum::http::header::CONTENT_TYPE, "image/png")], png) }
                }),
            );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}/login")
    });

    let fetched = keystead_client::icons::fetch_website_icon(&site).unwrap();
    let drawn = image::load_from_memory(&fetched).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (64, 64));

    // Kept in the login, encrypted: the list names it, and it comes back as it was.
    let (mut overview, details) = login("Site", "pw");
    overview.url = site.clone();
    overview.tile_image = fetched.clone().into();
    let id = alice.add(None, overview, details).unwrap();
    let row = alice
        .list()
        .unwrap()
        .into_iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!(row.tile_image_id.len(), 16);
    assert_eq!(alice.tile_image(id).unwrap(), fetched);

    // Another login for the same site gets it from there, without fetching.
    let other_page = site.replace("/login", "/account");
    assert_eq!(alice.saved_website_icon(&other_page), Some(fetched.clone()));
    assert_eq!(alice.saved_website_icon("https://elsewhere.example"), None);

    // Something that isn't a small PNG isn't kept.
    let (mut overview, details) = login("Bad", "pw");
    overview.tile_image = b"GIF89a".to_vec().into();
    assert!(alice.add(None, overview, details).is_err());
}

#[test]
fn several_logins_take_their_websites_icons_each_site_once_and_reset() {
    use std::io::Cursor;

    use keystead_client::{EditOutcome, WebsiteIconJob};

    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let mut icon = image::RgbaImage::new(64, 64);
    for pixel in icon.pixels_mut() {
        *pixel = image::Rgba([20, 120, 220, 255]);
    }
    let mut png = Vec::new();
    icon.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();

    let mut add = |name: &str, url: &str, tile: Option<(&str, &str)>, image: Option<&[u8]>| {
        let (mut overview, details) = login(name, "pw");
        overview.url = url.into();
        if let Some((color, icon)) = tile {
            overview.tile_color = color.into();
            overview.tile_icon = icon.into();
        }
        if let Some(image) = image {
            overview.tile_image = image.to_vec().into();
        }
        alice.add(None, overview, details).unwrap()
    };
    let alpha = add(
        "Alpha",
        "https://www.alpha.example/login",
        Some(("orange", "symbol:cloud")),
        None,
    );
    let alpha_too = add("Alpha admin", "alpha.example/admin", None, None);
    let beta = add("Beta", "https://beta.example", None, None);
    let beta_kept = add("Beta kept", "https://beta.example/x", None, Some(&png));
    let no_site = add("No site", "", None, None);

    // Alpha's two logins share one fetch; Beta's icon is already kept by another login;
    // the one that has its icon and the one with no website aren't asked about.
    let jobs = alice
        .website_icon_jobs(&[alpha, beta_kept, alpha_too, no_site, beta])
        .unwrap();
    assert_eq!(
        jobs,
        vec![
            WebsiteIconJob {
                site: "alpha.example".into(),
                url: "https://www.alpha.example/login".into(),
                saved: None,
                item_ids: vec![alpha, alpha_too],
            },
            WebsiteIconJob {
                site: "beta.example".into(),
                url: "https://beta.example".into(),
                saved: Some(png.clone()),
                item_ids: vec![beta],
            },
        ]
    );

    // The icon takes the symbol's place; the colour stays. Again, nothing new is saved.
    let EditOutcome::Saved { version } = alice.set_tile_image(alpha, &png).unwrap() else {
        panic!("not saved");
    };
    let (overview, _) = alice.open_item(alpha).unwrap();
    assert_eq!(overview.tile_image.as_slice(), png.as_slice());
    assert_eq!(
        (overview.tile_color.as_str(), overview.tile_icon.as_str()),
        ("orange", "")
    );
    assert!(matches!(
        alice.set_tile_image(alpha, &png).unwrap(),
        EditOutcome::Saved { version: again } if again == version
    ));
    assert!(alice.website_icon_jobs(&[alpha]).unwrap().is_empty());

    // Reset: the letter on the automatic colour; with nothing to reset, nothing is saved.
    let EditOutcome::Saved { version: reset } = alice.reset_tile(alpha).unwrap() else {
        panic!("not reset");
    };
    assert!(reset > version);
    let (overview, _) = alice.open_item(alpha).unwrap();
    assert!(overview.tile_image.is_empty());
    assert_eq!(
        (overview.tile_color.as_str(), overview.tile_icon.as_str()),
        ("", "")
    );
    let EditOutcome::Saved { version: first } = alice.reset_tile(no_site).unwrap() else {
        panic!("not saved");
    };
    assert_eq!(first, 1);
    assert_eq!(alice.history(no_site).unwrap().len(), 1);
}

#[test]
fn a_website_icon_is_found_through_redirects_and_on_big_pages() {
    use std::io::Cursor;

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let square = |colour: [u8; 4]| {
        let mut icon = image::RgbaImage::new(64, 64);
        for pixel in icon.pixels_mut() {
            *pixel = image::Rgba(colour);
        }
        let mut png = Vec::new();
        icon.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    };
    let serve = |address: &str, router: axum::Router| {
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind(address).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            port
        })
    };
    let png_route = |png: Vec<u8>| {
        axum::routing::get(move || {
            let png = png.clone();
            async move { ([(axum::http::header::CONTENT_TYPE, "image/png")], png) }
        })
    };
    // Far more than is read of a page; icons are named before it.
    let padding = "<!-- padding -->".repeat(64 * 1024);
    let colour_of = |png: &[u8]| image::load_from_memory(png).unwrap().to_rgba8()[(32, 32)].0;

    // As gmail.com: the login's site redirects by another (mail.google.com, whose
    // favicon.ico is the one) to a sign-in page too big to read whole, naming no icon.
    let sign_in_page = format!("<html><head><title>Sign in</title></head>{padding}</html>");
    let sign_in = serve(
        "127.0.0.1:0",
        axum::Router::new().route(
            "/sign-in",
            axum::routing::get(move || {
                let page = sign_in_page.clone();
                async move { axum::response::Html(page) }
            }),
        ),
    );
    let mail = serve(
        "[::1]:0",
        axum::Router::new()
            .route(
                "/mail/",
                axum::routing::get(move || async move {
                    axum::response::Redirect::to(&format!("http://127.0.0.1:{sign_in}/sign-in"))
                }),
            )
            .route("/favicon.ico", png_route(square([220, 30, 30, 255]))),
    );
    let site = serve(
        "127.0.0.1:0",
        axum::Router::new().route(
            "/",
            axum::routing::get(move || async move {
                axum::response::Redirect::to(&format!("http://[::1]:{mail}/mail/"))
            }),
        ),
    );
    let icon =
        keystead_client::icons::fetch_website_icon(&format!("http://127.0.0.1:{site}/login"))
            .unwrap();
    assert_eq!(colour_of(&icon), [220, 30, 30, 255]);

    // A page bigger than is read still gives the icons it names at the top.
    let big_page = format!(
        r#"<html><head><link rel="icon" href="/icon.png" sizes="64x64"></head>{padding}</html>"#
    );
    let big = serve(
        "127.0.0.1:0",
        axum::Router::new()
            .route(
                "/",
                axum::routing::get(move || {
                    let page = big_page.clone();
                    async move { axum::response::Html(page) }
                }),
            )
            .route("/icon.png", png_route(square([30, 90, 220, 255]))),
    );
    let icon =
        keystead_client::icons::fetch_website_icon(&format!("http://127.0.0.1:{big}")).unwrap();
    assert_eq!(colour_of(&icon), [30, 90, 220, 255]);
}

#[test]
fn a_subdomain_takes_its_main_sites_saved_icon_unless_it_has_its_own() {
    use std::io::Cursor;

    let fixture = Fixture::start();
    let Team { mut alice, .. } = team(&fixture);
    let square = |colour: [u8; 4]| {
        let mut icon = image::RgbaImage::new(64, 64);
        for pixel in icon.pixels_mut() {
            *pixel = image::Rgba(colour);
        }
        let mut png = Vec::new();
        icon.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    };
    let (main_icon, own_icon) = (square([20, 120, 220, 255]), square([220, 30, 30, 255]));
    let mut add = |name: &str, url: &str, image: Option<&[u8]>| {
        let (mut overview, details) = login(name, "pw");
        overview.url = url.into();
        if let Some(image) = image {
            overview.tile_image = image.to_vec().into();
        }
        alice.add(None, overview, details).unwrap()
    };
    add("Example", "https://www.example.com", Some(&main_icon));
    let status = add("Status", "https://status.example.com/incidents", None);
    add("Shop", "https://shop.example.com", Some(&own_icon));
    add("Pages", "https://github.io", Some(&main_icon));
    let alice_pages = add("Alice's pages", "https://alice.github.io", None);

    // status.example.com has none of its own: example.com's, without fetching.
    assert_eq!(
        alice.saved_website_icon("https://status.example.com/x"),
        Some(main_icon.clone())
    );
    let jobs = alice.website_icon_jobs(&[status, alice_pages]).unwrap();
    assert_eq!(jobs[0].saved, Some(main_icon.clone()));
    // shop.example.com keeps its own, which wins.
    assert_eq!(alice.saved_website_icon("shop.example.com"), Some(own_icon));
    // github.io is a suffix many share: nothing above alice.github.io is Alice's.
    assert_eq!(jobs[1].site, "alice.github.io");
    assert_eq!(jobs[1].saved, None);
}

#[test]
fn a_persons_picture_reaches_everyone_signed_and_goes_when_taken_away() {
    use std::io::Cursor;

    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_secret,
        ..
    } = team(&fixture);
    assert!(alice.server_takes_avatars());
    let mut photo = image::RgbaImage::new(200, 150);
    for pixel in photo.pixels_mut() {
        *pixel = image::Rgba([240, 150, 60, 255]);
    }
    let mut bytes = Vec::new();
    photo
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    let png = keystead_client::icons::avatar_png(&bytes).unwrap();
    let alice_id = alice.whoami().user_id;

    // Alice sets hers; Bob's next sync brings it, checked against her approved keys.
    alice.set_avatar(&png).unwrap();
    assert_eq!(alice.avatar(alice_id), Some(png.clone()));
    assert_eq!(bob.avatar(alice_id), None);
    bob.sync().unwrap();
    assert_eq!(bob.avatar(alice_id), Some(png.clone()));
    let row = bob
        .known_users()
        .into_iter()
        .find(|user| user.user_id == alice_id)
        .unwrap();
    assert_eq!(row.avatar_id, keystead_client::tile_image_id(&png));

    // Her other Mac gets it too, and sets a new one over it, version after version.
    let mut laptop = another_device(&fixture, &mut alice, &alice_secret, "Laptop");
    laptop.sync().unwrap();
    assert_eq!(laptop.avatar(alice_id), Some(png.clone()));
    let other = keystead_client::icons::avatar_png(&{
        let mut plain = Vec::new();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([30, 90, 220, 255]))
            .write_to(&mut Cursor::new(&mut plain), image::ImageFormat::Png)
            .unwrap();
        plain
    })
    .unwrap();
    laptop.set_avatar(&other).unwrap();
    // The first Mac still has version 1, so its next change goes over the laptop's.
    alice.remove_avatar().unwrap();
    bob.sync().unwrap();
    assert_eq!(bob.avatar(alice_id), None);
    assert!(
        bob.known_users()
            .iter()
            .all(|user| user.avatar_id.is_empty())
    );
}

/// What an app reads from the local copy after each sync, as the Mac's lists do: any
/// that fails, by name and error.
fn app_reload(vault: &mut Vault) -> Vec<String> {
    let mut failed = Vec::new();
    if let Err(error) = vault.list() {
        failed.push(format!("list: {error:#}"));
    }
    if let Err(error) = vault.to_change() {
        failed.push(format!("to_change: {error:#}"));
    }
    if let Err(error) = vault.folder_roles() {
        failed.push(format!("folder_roles: {error:#}"));
    }
    failed
}

/// A plain picture of one colour, as an app draws one.
fn picture(rgb: [u8; 3]) -> Vec<u8> {
    use std::io::Cursor;

    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([rgb[0], rgb[1], rgb[2], 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    keystead_client::icons::avatar_png(&bytes).unwrap()
}

#[test]
fn a_persons_picture_stays_when_they_change_their_kit() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    let (alices, bobs) = (picture([240, 150, 60]), picture([30, 90, 220]));
    alice.set_avatar(&alices).unwrap();
    bob.set_avatar(&bobs).unwrap();
    carol.sync().unwrap();
    assert_eq!(carol.avatar(alice_id), Some(alices.clone()));
    assert_eq!(carol.avatar(bob_id), Some(bobs.clone()));

    // The owner's change: their device signs their picture again with the new keys.
    let owner_secret = AccountSecret::generate();
    alice.start_kit_change(&owner_secret).unwrap();
    let summary = alice.sync().unwrap();
    assert!(summary.kit_changed, "{:?}", summary.rekey_problems);
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    alice.sync().unwrap();
    assert_eq!(alice.avatar(alice_id), Some(alices.clone()));

    // A member's change, once the owner approves it.
    let bob_secret = AccountSecret::generate();
    let started = bob.start_kit_change(&bob_secret).unwrap();
    bob.sync().unwrap();
    alice
        .approve_recovery(bob_id, &started.fingerprint)
        .unwrap();
    let summary = bob.sync().unwrap();
    assert!(summary.kit_changed, "{:?}", summary.rekey_problems);
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    bob.sync().unwrap();
    assert_eq!(bob.avatar(bob_id), Some(bobs.clone()));

    // Everyone sees both pictures, checked against the new keys: a device added from
    // either new kit, which fetches them afresh, and Carol's.
    let owner = alice.whoami().fingerprint;
    for mut vault in [
        from_kit(&fixture, "Alice's laptop", &owner_secret, None).unwrap(),
        from_kit(&fixture, "Bob's laptop", &bob_secret, Some(&owner)).unwrap(),
    ] {
        vault.sync().unwrap();
        assert_eq!(vault.avatar(alice_id), Some(alices.clone()));
        assert_eq!(vault.avatar(bob_id), Some(bobs.clone()));
    }
    carol.sync().unwrap();
    carol.sync().unwrap();
    assert_eq!(carol.avatar(alice_id), Some(alices.clone()));
    assert_eq!(carol.avatar(bob_id), Some(bobs.clone()));

    // And either sets a new one over it.
    let later = picture([20, 160, 90]);
    alice.set_avatar(&later).unwrap();
    carol.sync().unwrap();
    assert_eq!(carol.avatar(alice_id), Some(later));
}

#[test]
fn the_owners_change_finishes_on_the_first_unlock_after_the_wait() {
    use keystead_core::settings::HealthProblem::Weak;

    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    // Everything an owner's account has: folders shared with members and with a group, a
    // login of their own, logins shared directly each way, settings, a picture, escrow
    // from a member, another device and an invite nobody used.
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice.create_group("Ops", &[bob_id, carol_id]).unwrap();
    alice.create_folder("Staging").unwrap();
    alice
        .share_folder_with_group("Staging", "Ops", Role::View)
        .unwrap();
    let (overview, details) = login("Staging DB", "staging-pw");
    let staging = alice.add(Some("Staging"), overview, details).unwrap();
    let (overview, details) = login("Alice's bank", "4lice");
    let bank = alice.add(None, overview, details).unwrap();
    let (overview, details) = login("Shared with Bob", "for-bob");
    let to_bob = alice.add(None, overview, details).unwrap();
    alice.share_item(to_bob, bob_id, Role::View).unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("From Bob", "from-bob");
    let from_bob = bob.add(None, overview, details).unwrap();
    bob.share_item(from_bob, alice_id, Role::Edit).unwrap();
    bob.set_escrow(true).unwrap();
    alice.sync().unwrap();
    alice.ignore_health(bank, &[Weak]).unwrap();
    alice.set_avatar(&picture([240, 150, 60])).unwrap();
    let _desktop = add_device_from(&fixture, &mut alice, &alice_secret, "Desktop");
    alice.invite("Dave").unwrap();
    alice.sync().unwrap();

    // The owner starts the change, and locks. (The test server has no wait: a sync now
    // would finish it.)
    let new_secret = AccountSecret::generate();
    alice.start_kit_change(&new_secret).unwrap();
    drop(alice);

    // After the wait, they unlock with the account's secret as the platform keeps it, the
    // new one too, and the first sync finishes the change.
    let mut alice = Vault::open(
        &fixture.profile("alice"),
        &alice_secret,
        alice_signer.clone(),
    )
    .unwrap();
    alice.resume_kit_change(&new_secret);
    let summary = alice.sync().unwrap();
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    assert!(summary.kit_changed, "{:?}", summary.rekey_problems);
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    // The next sync gives the groups she's in their new keys, with hers.
    let summary = alice.sync().unwrap();
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    assert!(
        summary.rekey_problems.is_empty(),
        "{:?}",
        summary.rekey_problems
    );
    for (item, password) in [
        (aws, "s3cret"),
        (staging, "staging-pw"),
        (bank, "4lice"),
        (to_bob, "for-bob"),
    ] {
        assert_eq!(alice.open_item(item).unwrap().1.password, password);
    }
    assert_eq!(alice.health_ignored(bank), [Weak].into());
    // Locked and unlocked again with the new secret, as the platform keeps it now.
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &new_secret, alice_signer).unwrap();
    alice.sync().unwrap();
    assert_eq!(alice.open_item(bank).unwrap().1.password, "4lice");
    assert_eq!(alice.health_ignored(bank), [Weak].into());
    bob.sync().unwrap();
    assert_eq!(bob.open_item(staging).unwrap().1.password, "staging-pw");
    // What Bob shared with her comes back through his app, once he has synced.
    alice.sync().unwrap();
    assert_eq!(alice.open_item(from_bob).unwrap().1.password, "from-bob");
}

#[test]
fn the_owners_change_finishes_when_the_answer_to_finishing_it_is_lost() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let (alice_id, bob_id) = (alice.whoami().user_id, bob.whoami().user_id);
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice.create_group("Ops", &[bob_id, carol_id]).unwrap();
    alice.create_folder("Staging").unwrap();
    alice
        .share_folder_with_group("Staging", "Ops", Role::View)
        .unwrap();
    let (overview, details) = login("Staging DB", "staging-pw");
    let staging = alice.add(Some("Staging"), overview, details).unwrap();
    let (overview, details) = login("Alice's bank", "4lice");
    let bank = alice.add(None, overview, details).unwrap();
    bob.sync().unwrap();
    let (overview, details) = login("From Bob", "from-bob");
    let from_bob = bob.add(None, overview, details).unwrap();
    bob.share_item(from_bob, alice_id, Role::Edit).unwrap();
    alice.sync().unwrap();

    let new_secret = AccountSecret::generate();
    alice.start_kit_change(&new_secret).unwrap();
    drop(alice);
    let mut alice = Vault::open(
        &fixture.profile("alice"),
        &alice_secret,
        alice_signer.clone(),
    )
    .unwrap();
    alice.resume_kit_change(&new_secret);

    // The server finishes the change, but the answer never reaches her Mac.
    fixture.lose_answer("/v1/owner/key-change/finish");
    let first = alice.sync();
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    // The app syncs again, as it does after one with problems.
    let mut changed = first.as_ref().is_ok_and(|summary| summary.kit_changed);
    let mut problems = Vec::new();
    for _ in 0..3 {
        let summary = alice.sync().unwrap();
        assert_eq!(app_reload(&mut alice), Vec::<String>::new());
        changed |= summary.kit_changed;
        problems.extend(summary.rekey_problems);
    }
    assert!(changed, "{problems:?}");
    assert!(problems.is_empty(), "{problems:?}");
    for (item, password) in [(aws, "s3cret"), (staging, "staging-pw"), (bank, "4lice")] {
        assert_eq!(alice.open_item(item).unwrap().1.password, password);
    }
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &new_secret, alice_signer).unwrap();
    let summary = alice.sync().unwrap();
    assert!(summary.rekey_problems.is_empty(), "{summary:?}");
    assert_eq!(alice.open_item(bank).unwrap().1.password, "4lice");
    bob.sync().unwrap();
    assert_eq!(bob.open_item(staging).unwrap().1.password, "staging-pw");
}

#[test]
fn a_change_the_app_never_heard_was_done_finishes_on_the_next_unlock() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice.create_group("Ops", &[bob_id, carol_id]).unwrap();
    alice.create_folder("Staging").unwrap();
    alice
        .share_folder_with_group("Staging", "Ops", Role::View)
        .unwrap();
    let (overview, details) = login("Staging DB", "staging-pw");
    let staging = alice.add(Some("Staging"), overview, details).unwrap();
    let (overview, details) = login("Alice's bank", "4lice");
    let bank = alice.add(None, overview, details).unwrap();

    // The sync that finishes the change moves this device to the new keys, but the app
    // never hears it (it locked meanwhile), so the platform still keeps the old secret as
    // the account's, and the new one as waiting.
    let new_secret = AccountSecret::generate();
    alice.start_kit_change(&new_secret).unwrap();
    assert!(alice.sync().unwrap().kit_changed);
    drop(alice);

    // Unlocked with them again: the lists open as before, and the first sync says the
    // change is done, for the platform to keep the new secret, with nothing failing.
    let mut alice = Vault::open(
        &fixture.profile("alice"),
        &alice_secret,
        alice_signer.clone(),
    )
    .unwrap();
    alice.resume_kit_change(&new_secret);
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    let summary = alice.sync().unwrap();
    assert!(summary.kit_changed, "{summary:?}");
    assert!(summary.rekey_problems.is_empty(), "{summary:?}");
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    let summary = alice.sync().unwrap();
    assert!(summary.rekey_problems.is_empty(), "{summary:?}");
    for (item, password) in [(aws, "s3cret"), (staging, "staging-pw"), (bank, "4lice")] {
        assert_eq!(alice.open_item(item).unwrap().1.password, password);
    }
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &new_secret, alice_signer).unwrap();
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    let summary = alice.sync().unwrap();
    assert!(summary.rekey_problems.is_empty(), "{summary:?}");
    assert_eq!(alice.open_item(bank).unwrap().1.password, "4lice");
    bob.sync().unwrap();
    assert_eq!(bob.open_item(staging).unwrap().1.password, "staging-pw");
}

#[test]
fn a_sync_that_fails_after_moving_to_the_new_keys_leaves_the_next_to_say_so() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Production").unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    let (overview, details) = login("AWS root", "s3cret");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice.create_group("Ops", &[bob_id]).unwrap();
    alice.sync().unwrap();
    let new_secret = AccountSecret::generate();
    let started = alice.start_kit_change(&new_secret).unwrap();

    // The sync that finishes it moves to the new keys, then can't fetch what changed.
    fixture.lose_answer_after("/v1/sync", 1);
    assert!(alice.sync().is_err());
    assert_eq!(alice.whoami().fingerprint, started.fingerprint);
    // The next one says the change is done, for the platform to keep the new secret.
    let summary = alice.sync().unwrap();
    assert!(summary.kit_changed, "{summary:?}");
    let summary = alice.sync().unwrap();
    assert!(!summary.kit_changed, "{summary:?}");
    assert!(summary.rekey_problems.is_empty(), "{summary:?}");
    drop(alice);
    let mut alice = Vault::open(&fixture.profile("alice"), &new_secret, alice_signer).unwrap();
    assert_eq!(app_reload(&mut alice), Vec::<String>::new());
    alice.sync().unwrap();
    assert_eq!(alice.open_item(aws).unwrap().1.password, "s3cret");
    bob.sync().unwrap();
    assert_eq!(bob.open_item(aws).unwrap().1.password, "s3cret");
}

#[test]
fn after_a_recovery_the_old_picture_is_gone_and_a_new_one_can_be_set() {
    use keystead_client::{claim_recovery, finish_recovery};

    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    bob.set_avatar(&picture([30, 90, 220])).unwrap();

    // Bob loses everything, and comes back with the owner's help: whoever has his old keys
    // may have set that picture, so it counts as none.
    let line = alice.start_recovery(bob_id, false).unwrap();
    let secret = AccountSecret::generate();
    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let device_id = DeviceId::random();
    let claim = claim_recovery(
        &line,
        &new_device(&fixture, &secret, device_id, signer.clone()),
    )
    .unwrap();
    alice.approve_recovery(bob_id, &claim.fingerprint).unwrap();
    let mut new_bob = finish_recovery(
        &fixture.profile("new-bob"),
        new_device(&fixture, &secret, device_id, signer),
        &line,
    )
    .unwrap();
    new_bob.sync().unwrap();
    assert_eq!(new_bob.avatar(bob_id), None);
    alice.sync().unwrap();
    assert_eq!(alice.avatar(bob_id), None);

    // A new one goes over the old one on the server, signed with his new keys.
    let new = picture([200, 40, 120]);
    new_bob.set_avatar(&new).unwrap();
    assert_eq!(new_bob.avatar(bob_id), Some(new.clone()));
    alice.sync().unwrap();
    assert_eq!(alice.avatar(bob_id), Some(new));
}

/// Waits as a device does, on a thread of its own, for up to `seconds`: what it came to,
/// and how long it took.
fn wait_aside(
    vault: &mut Vault,
    seconds: u64,
) -> std::thread::JoinHandle<(Waited, std::time::Duration)> {
    let wait = vault.begin_wait();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        (wait.wait(seconds).unwrap(), started.elapsed())
    })
}

#[test]
fn a_wait_ends_when_something_you_see_changes_and_only_then() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    bob.will_wait_for_changes();
    bob.sync().unwrap();

    // An app that waits for changes: the first sync after unlocking takes what the server
    // has then, so the first wait after it waits, rather than answering at once and
    // calling for the same sync again.
    assert_eq!(bob.begin_wait().wait(1).unwrap(), Waited::Quiet);

    // Alice's own login, which Bob can't see, doesn't end his wait.
    let waiting = wait_aside(&mut bob, 3);
    let (overview, details) = login("Bank", "pw");
    let bank = alice.add(None, overview, details).unwrap();
    let (waited, took) = waiting.join().unwrap();
    assert_eq!(waited, Waited::Quiet);
    assert!(took >= std::time::Duration::from_secs(3), "{took:?}");

    // Shared with him, it does, at once; a sync brings it, and the next wait is quiet.
    let waiting = wait_aside(&mut bob, 30);
    std::thread::sleep(std::time::Duration::from_millis(200));
    alice.share_item(bank, bob_id, Role::View).unwrap();
    let (waited, took) = waiting.join().unwrap();
    assert_eq!(waited, Waited::Changed);
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    bob.sync().unwrap();
    assert_eq!(bob.list().unwrap()[0].name, "Bank");
    assert_eq!(bob.begin_wait().wait(1).unwrap(), Waited::Quiet);

    // So does a change to the team's lists: Carol approved.
    let waiting = wait_aside(&mut bob, 30);
    let carol_id = carol.whoami().user_id;
    alice
        .approve(carol_id, &carol.whoami().fingerprint)
        .unwrap();
    assert_eq!(waiting.join().unwrap().0, Waited::Changed);

    // Until a sync brings it, waiting again says so at once.
    assert_eq!(bob.begin_wait().wait(30).unwrap(), Waited::Changed);
    bob.sync().unwrap();
    assert!(
        bob.known_users()
            .iter()
            .any(|user| user.user_id == carol_id && user.approved)
    );
    assert_eq!(bob.begin_wait().wait(1).unwrap(), Waited::Quiet);
}

#[test]
fn a_server_before_0_31_0_says_it_cant_wait() {
    let fixture = Fixture::start();
    let Team { mut bob, .. } = team(&fixture);
    bob.sync().unwrap();
    fixture.before_waiting.store(true, Ordering::Relaxed);
    assert_eq!(bob.begin_wait().wait(30).unwrap(), Waited::Unsupported);
}

/// The owner signs a removal, with a list of what they had signed by then, so a server
/// can't take it back: apps keep it, don't share with them again, and take from them only
/// what's on the list. What they saved before still reaches a device that was off
/// meanwhile.
#[test]
fn a_signed_removal_stays_and_what_they_sign_afterwards_is_refused() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        mut bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    let password = |vault: &Vault, item| vault.open_item(item).unwrap().1.password.clone();
    let removed = |vault: &Vault| {
        vault
            .known_users()
            .iter()
            .any(|user| user.user_id == bob_id && user.removed)
    };
    alice.create_folder("Production").unwrap();
    let (overview, details) = login("AWS root", "first");
    let aws = alice.add(Some("Production"), overview, details).unwrap();
    alice
        .share_folder("Production", bob_id, Role::Edit)
        .unwrap();
    alice
        .share_folder("Production", carol_identity.user_id, Role::Edit)
        .unwrap();
    bob.sync().unwrap();
    carol.sync().unwrap();

    // Bob changes the password twice before he's removed. The server holds the second
    // change back, as one that lies would, to pass it on later as if from before.
    bob.edit(aws, "bobs").unwrap();
    let before = bob.profile().items[&aws].clone();
    bob.edit(aws, "bobs-later").unwrap();
    let later = bob.profile().items[&aws].clone();
    put_back(&fixture, &before);
    alice.remove_user(bob_id).unwrap();

    // Carol's Mac was off meanwhile: its sync brings the removal, and Bob's first change,
    // which is on the list, so it counts.
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rejected, 0);
    assert_eq!(password(&carol, aws), "bobs");
    assert!(removed(&carol));

    // The second isn't on the list: refused, as anything he signs after the removal.
    put_back(&fixture, &later);
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rejected, 1);
    assert_eq!(password(&carol, aws), "bobs");

    // The server takes the removal back: Carol's app keeps it, and won't share with him.
    fixture.lie(&format!(
        "UPDATE users SET removed_at = NULL, removal = NULL, removal_signed = NULL
         WHERE id = {bob_id}"
    ));
    carol.sync().unwrap();
    assert!(removed(&carol));
    let (overview, details) = login("Bank", "pw");
    let bank = carol.add(None, overview, details).unwrap();
    assert!(carol.share_item(bank, bob_id, Role::View).is_err());
}

/// A folder still naming someone the owner removed gets a new key from a manager's app,
/// even if the server never asks for one; the new key isn't for them.
#[test]
fn a_folder_naming_someone_removed_gets_a_new_key_unasked() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        mut carol,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    carol.sync().unwrap();
    carol.create_folder("Ops").unwrap();
    carol.share_folder("Ops", bob_id, Role::Edit).unwrap();
    let ops = *carol.profile().folders.keys().next().unwrap();
    assert_eq!(carol.profile().folders[&ops].generation, 0);

    // Alice removes Bob; the server keeps quiet about the folder needing a new key, and
    // lists him in it still.
    let wrapped: String = {
        let path = fixture.root.join("server.sqlite");
        fixture._runtime.block_on(async {
            let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
            let pool = sqlx::SqlitePool::connect_with(options).await.unwrap();
            let sql = format!("SELECT wrapped_key FROM members WHERE user_id = {bob_id}");
            let wrapped = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(&pool)
                .await
                .unwrap();
            pool.close().await;
            wrapped
        })
    };
    alice.remove_user(bob_id).unwrap();
    fixture.lie(&format!(
        "UPDATE folders SET needs_rekey = 0;
         INSERT INTO members (user_id, folder_id, joined_seq, wrapped_key, role)
             SELECT {bob_id}, id, 1, '{wrapped}', 'edit' FROM folders"
    ));
    // Carol's app makes a new key without being asked, but not for Bob; the server won't
    // take it without him, and she's told.
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rekeyed, 0);
    assert_eq!(summary.rekey_problems.len(), 1);
    assert_eq!(carol.profile().folders[&ops].generation, 0);

    // Once it stops listing him, the new key goes through, for Carol alone.
    fixture.lie(&format!("DELETE FROM members WHERE user_id = {bob_id}"));
    let summary = carol.sync().unwrap();
    assert_eq!(summary.rekeyed, 1, "{:?}", summary.rekey_problems);
    carol.sync().unwrap();
    let record = &carol.profile().folders[&ops];
    assert_eq!(record.generation, 1);
    assert!(!record.entries.last().unwrap().members.contains(&bob_id));
}

/// Removals from before they were signed get the owner's signature on the owner's next
/// sync, and other apps keep them from then on.
#[test]
fn the_owners_app_signs_removals_from_before() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        mut carol,
        alice_signer,
        ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol_identity = carol.whoami();
    alice
        .approve(carol_identity.user_id, &carol_identity.fingerprint)
        .unwrap();
    // Removed as by an app before 0.32.0: unsigned.
    let mut as_alice = Client::new(&fixture.url);
    as_alice
        .sign_in(alice.profile().device_id, alice_signer.as_ref())
        .unwrap();
    let unsigned = keystead_core::api::RemoveUserRequest {
        promotions: Vec::new(),
        removal: None,
        signed_before: None,
    };
    let path = format!("/v1/users/{bob_id}/removal");
    as_alice.post::<_, ()>(&path, &unsigned).unwrap();
    carol.sync().unwrap();
    assert!(!carol.profile().removals.contains(&bob_id));
    // The owner's app signs it at its next sync, and keeps it at once.
    alice.sync().unwrap();
    assert!(alice.profile().removals.contains(&bob_id));
    carol.sync().unwrap();
    assert!(carol.profile().removals.contains(&bob_id));
    assert!(
        carol
            .profile()
            .signed_before(bob_id, 0)
            .is_some_and(|list| list.removal)
    );
}

#[test]
fn label_and_avatars_split_migrate_and_clean_up_on_sign_out() {
    let fixture = Fixture::start();
    let Team {
        mut alice,
        bob,
        alice_secret,
        alice_signer,
        ..
    } = team(&fixture);
    let alice_id = alice.whoami().user_id;
    let bob_id = bob.whoami().user_id;
    let png = picture([220, 110, 40]);
    alice.set_avatar(&png).unwrap();
    alice.sync().unwrap();

    let profile_path = fixture.profile("alice");
    let dir = profile_path.parent().unwrap();
    let label_path = dir.join("label.json");
    let avatars_path = dir.join("avatars.json");
    assert!(profile_path.exists());
    assert!(label_path.exists());
    assert!(avatars_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&profile_path, &label_path, &avatars_path] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "unexpected mode {mode:o} on {path:?}");
        }
    }

    // profile.json on disk omits avatars once split to avatars.json.
    let profile_disk = std::fs::read_to_string(&profile_path).unwrap();
    assert!(!profile_disk.contains("\"avatars\""));
    let label = keystead_client::profile::Profile::account_label(&profile_path).unwrap();
    assert_eq!(label.name, "Alice");
    assert_eq!(label.avatar, png);
    assert!(
        kit_devices_while_locked(&profile_path)
            .unwrap()
            .is_some_and(|devices| devices.is_empty())
    );

    // Legacy monolithic profile.json (without label.json or avatars.json) loads and
    // migrates cleanly on the next save.
    let in_memory_full = serde_json::to_string(alice.profile()).unwrap();
    assert!(in_memory_full.contains("\"avatars\""));
    drop(alice);
    std::fs::remove_file(&label_path).unwrap();
    std::fs::remove_file(&avatars_path).unwrap();
    std::fs::write(&profile_path, &in_memory_full).unwrap();

    let legacy_label = keystead_client::profile::Profile::account_label(&profile_path).unwrap();
    assert_eq!(legacy_label.name, "Alice");
    assert_eq!(legacy_label.avatar, png);

    let mut reopened = Vault::open(&profile_path, &alice_secret, alice_signer).unwrap();
    assert_eq!(reopened.avatar(alice_id), Some(png));
    reopened.create_folder("Migrated").unwrap();
    let _ = bob_id;
    assert!(label_path.exists());
    assert!(avatars_path.exists());

    // Signing out deletes profile.json and both sibling files.
    assert_eq!(reopened.sign_out().unwrap(), None);
    assert!(!profile_path.exists());
    assert!(!label_path.exists());
    assert!(!avatars_path.exists());
}

#[test]
fn idle_and_self_echo_syncs_report_unchanged_while_peer_changes_report_changed() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    alice.create_folder("Shared").unwrap();
    alice.share_folder("Shared", bob_id, Role::Edit).unwrap();
    let first_bob = bob.sync().unwrap();
    assert!(first_bob.changed);
    assert!(!bob.sync().unwrap().changed);

    // Alice saves a login in Shared: her own subsequent sync only advances her cursor /
    // seen_copy over the version she already holds, so changed is false; Bob's sync
    // receives the new login, so changed is true.
    let _ = alice.sync().unwrap();
    let (overview, details) = login("Service", "pw-1");
    let item = alice.add(Some("Shared"), overview, details).unwrap();
    let echo = alice.sync().unwrap();
    assert!(!echo.changed);
    assert!(!alice.sync().unwrap().changed);

    let peer = bob.sync().unwrap();
    assert!(peer.changed);
    assert!(!bob.sync().unwrap().changed);

    // Editing locally also produces no self-echo reload.
    bob.edit(item, "pw-2").unwrap();
    assert!(!bob.sync().unwrap().changed);
    assert!(alice.sync().unwrap().changed);
}

#[test]
fn batched_tiles_moves_dismiss_item_and_prepared_export_work_in_bulk() {
    let fixture = Fixture::start();
    let Team {
        mut alice, mut bob, ..
    } = team(&fixture);
    let bob_id = bob.whoami().user_id;
    let carol = invited(&fixture, &mut alice, "Carol-2", true);
    alice.sync().unwrap();

    alice.create_folder("One").unwrap();
    alice.create_folder("Two").unwrap();
    alice.share_folder("One", bob_id, Role::View).unwrap();
    alice.share_folder("One", carol, Role::View).unwrap();

    let mut ids = Vec::new();
    for idx in 0..5 {
        let (overview, details) = login(&format!("App {idx}"), &format!("secret-{idx}"));
        ids.push(alice.add(Some("One"), overview, details).unwrap());
    }
    fixture.single_saves.store(0, Ordering::Relaxed);

    // Batch tile updates & resets use POST /v1/items rather than single PUTs.
    let icon = picture([40, 120, 210]);
    let updates: Vec<(ItemId, Vec<u8>)> = ids.iter().map(|&id| (id, icon.clone())).collect();
    let set_summary = alice.set_tile_images(&updates).unwrap();
    assert_eq!(set_summary.changed, 5);
    assert_eq!(fixture.single_saves.load(Ordering::Relaxed), 0);
    assert!(
        alice
            .list()
            .unwrap()
            .iter()
            .all(|row| !row.tile_image_id.is_empty())
    );

    let reset_summary = alice.reset_tiles(&ids).unwrap();
    assert_eq!(reset_summary.changed, 5);
    assert_eq!(fixture.single_saves.load(Ordering::Relaxed), 0);
    assert!(
        alice
            .list()
            .unwrap()
            .iter()
            .all(|row| row.tile_image_id.is_empty())
    );

    // Removing two viewers puts multiple exposures on ids[0]; dismiss_item clears them all.
    alice.remove_from_folder("One", bob_id).unwrap();
    alice.remove_from_folder("One", carol).unwrap();
    alice.sync().unwrap();
    assert_eq!(
        alice
            .to_change()
            .unwrap()
            .iter()
            .filter(|e| e.item_id == ids[0])
            .count(),
        2
    );
    assert_eq!(alice.dismiss_item(ids[0]).unwrap(), 2);
    assert!(
        alice
            .to_change()
            .unwrap()
            .iter()
            .all(|e| e.item_id != ids[0])
    );
    let _ = &mut bob;

    // Batch move_many moves all 5 items to folder Two with zero single-item PUTs.
    fixture.single_saves.store(0, Ordering::Relaxed);
    let moved = alice.move_many(&ids, Some("Two")).unwrap();
    assert_eq!(moved.moved, 5);
    assert_eq!(fixture.single_saves.load(Ordering::Relaxed), 0);
    assert!(
        alice
            .list()
            .unwrap()
            .iter()
            .all(|row| row.folder.as_deref() == Some("Two"))
    );

    // prepare_export_kdbx collects plaintext under the vault and encrypts outside it.
    let passphrase = "correct horse battery staple";
    let prepared = alice.prepare_export_kdbx(passphrase).unwrap();
    assert_eq!((prepared.logins(), prepared.left_out()), (5, 0));
    drop(alice);
    let exported = prepared.encrypt(passphrase).unwrap();
    let imported = keystead_client::read_kdbx(&exported.file, passphrase).unwrap();
    assert_eq!(imported.len(), 5);
}
