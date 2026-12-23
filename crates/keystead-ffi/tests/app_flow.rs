//! The calls the Mac app makes, through the API Swift sees, against a real server on a
//! local port: an owner sets up, invites and approves a member, shares a folder, and both
//! use it. Both devices sign the way the Mac's Secure Enclave key does.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use keystead_core::keys::AccountSecret;
use keystead_ffi::{
    CoreError, DeviceSigner, FolderLogin, LoginFields, RelatedLogin, Role, SaveOutcome, Vault,
    account_secret_from_recovery_words, archived_folders, new_device_id, parse_invite,
    recovery_words,
};
use keystead_server::AppState;
use p256::ecdsa::signature::Signer as _;

/// ECDSA P-256 with a SEC1 public key and raw r‖s signatures, like `SecureEnclaveSigner`.
struct EnclaveLikeSigner(p256::ecdsa::SigningKey);

impl DeviceSigner for EnclaveLikeSigner {
    fn public_key(&self) -> Vec<u8> {
        self.0
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }

    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, CoreError> {
        let signature: p256::ecdsa::Signature = self.0.sign(&message);
        Ok(signature.to_bytes().to_vec())
    }
}

fn signer() -> Arc<dyn DeviceSigner> {
    // From random bytes, like a Secure Enclave key: one out of range is all but
    // impossible, and tried again.
    loop {
        if let Ok(key) = p256::ecdsa::SigningKey::from_slice(AccountSecret::generate().as_bytes()) {
            return Arc::new(EnclaveLikeSigner(key));
        }
    }
}

fn account_secret() -> Vec<u8> {
    AccountSecret::generate().as_bytes().to_vec()
}

struct Server {
    _runtime: tokio::runtime::Runtime,
    url: String,
    setup_code: String,
    root: PathBuf,
}

impl Server {
    fn start() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "keystead-ffi-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (state, setup_code, listener) = runtime.block_on(async {
            let state = AppState::open(&root.join("server.sqlite")).await.unwrap();
            let code = state.pending_setup_code().await.unwrap().unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            (state, code, listener)
        });
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(async move {
            axum::serve(listener, keystead_server::router(state))
                .await
                .unwrap();
        });
        Self {
            _runtime: runtime,
            url,
            setup_code,
            root,
        }
    }

    fn profile(&self, who: &str) -> String {
        let directory = self.root.join(who);
        std::fs::create_dir_all(&directory).unwrap();
        directory
            .join("profile.json")
            .to_string_lossy()
            .into_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn an_owner_sets_up_invites_approves_and_shares() {
    let server = Server::start();

    // The setup code as copied from a log: with stray whitespace.
    let owner = Vault::setup(
        server.profile("owner"),
        server.url.clone(),
        format!("  {}\n", server.setup_code),
        "Olivia".into(),
        account_secret(),
        new_device_id(),
        "Test Mac".into(),
        signer(),
    )
    .unwrap();
    assert!(owner.identity().unwrap().is_owner);

    // The member pastes the invite, wrapped onto several lines by a mail client.
    let invitation = owner.invite("Mo".into()).unwrap();
    let pasted = parse_invite(invitation.command.replace(' ', "\n")).unwrap();
    assert_eq!(pasted.key, invitation.key);
    assert!(pasted.key.is_some());
    let member_secret = account_secret();
    let member_signer = signer();
    // Without the invite's key, as with an owner before 0.18.0: the owner compares
    // fingerprints.
    let member = Vault::join(
        server.profile("member"),
        pasted.server,
        pasted.token,
        pasted.owner_fingerprint,
        None,
        member_secret.clone(),
        new_device_id(),
        "Test Mac".into(),
        member_signer.clone(),
    )
    .unwrap();
    let them = member.identity().unwrap();
    assert!(!them.is_owner);
    assert!(
        member.invite("Eve".into()).is_err(),
        "only the owner invites"
    );

    let users = owner.users().unwrap();
    assert_eq!(users.len(), 2);
    let waiting = users
        .iter()
        .find(|user| user.user_id == them.user_id)
        .unwrap();
    assert!(!waiting.approved && !waiting.is_owner);
    assert!(users.iter().any(|user| user.is_owner && user.approved));

    // A wrong fingerprint is refused; the right one is accepted however it was typed.
    assert!(
        owner
            .approve(them.user_id, "0000-0000-0000-0000-0000".into())
            .is_err()
    );
    let typed = them.fingerprint.to_uppercase().replace('-', " ");
    assert_eq!(owner.approve(them.user_id, typed).unwrap(), "Mo");
    assert!(owner.users().unwrap().iter().all(|user| user.approved));

    // With it, the owner's next sync approves them, with nothing to compare.
    let invitation = owner.invite("Kai".into()).unwrap();
    let kai = Vault::join(
        server.profile("kai"),
        invitation.server,
        invitation.token,
        invitation.owner_fingerprint,
        invitation.key,
        account_secret(),
        new_device_id(),
        "Test Mac".into(),
        signer(),
    )
    .unwrap();
    let kai = kai.identity().unwrap();
    assert_eq!(owner.sync().unwrap().approved, ["Kai"]);
    let users = owner.known_users().unwrap();
    let approved = users
        .iter()
        .find(|user| user.user_id == kai.user_id)
        .unwrap();
    assert!(approved.approved && !approved.invite_mismatch);

    owner.create_folder("Production".into()).unwrap();
    owner
        .add_login(
            Some("Production".into()),
            LoginFields {
                name: "AWS root".into(),
                username: "root@example.com".into(),
                url: "https://aws.amazon.com".into(),
                password: "s3cret".into(),
                notes: String::new(),
                one_time_code: String::new(),
                fields: Vec::new(),
                description: String::new(),
                password_label: String::new(),
                tile_color: String::new(),
                tile_icon: String::new(),
                tile_image: None,
                sign_in: String::new(),
                sign_in_login: String::new(),
                related: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!(
        owner
            .share_folder("Production".into(), them.user_id, Role::Edit)
            .unwrap(),
        "Mo"
    );

    // The member unlocks again later, from the saved profile, and sees the shared login.
    // Locked, the lock screen can say whose account it is and where, without unlocking.
    drop(member);
    let account = keystead_ffi::locked_account(server.profile("member")).unwrap();
    assert_eq!(account.name, "Mo");
    assert!(account.server.starts_with("http"));
    assert!(keystead_ffi::locked_account(server.profile("nobody")).is_none());
    let member = Vault::open(server.profile("member"), member_secret, member_signer).unwrap();
    assert_eq!(member.sync().unwrap().rejected, 0);
    assert_eq!(member.folders().unwrap(), ["Production"]);
    let items = member.items().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].username, "root@example.com");
    assert_eq!(member.password(items[0].id.clone()).unwrap(), "s3cret");

    let change = member
        .change_password(items[0].id.clone(), "rotated".into())
        .unwrap();
    assert!(matches!(change, SaveOutcome::Saved { version: 2 }));
    owner.sync().unwrap();
    assert_eq!(owner.password(items[0].id.clone()).unwrap(), "rotated");

    // A login of the owner's own, outside folders, reaches the member once shared.
    owner
        .add_login(
            None,
            LoginFields {
                name: "Bank".into(),
                username: String::new(),
                url: String::new(),
                password: "own".into(),
                notes: "PIN 1234".into(),
                one_time_code: String::new(),
                fields: Vec::new(),
                description: String::new(),
                password_label: String::new(),
                tile_color: String::new(),
                tile_icon: String::new(),
                tile_image: None,
                sign_in: String::new(),
                sign_in_login: String::new(),
                related: Vec::new(),
            },
        )
        .unwrap();
    let bank = owner
        .items()
        .unwrap()
        .into_iter()
        .find(|item| item.name == "Bank")
        .unwrap();
    assert_eq!(bank.folder, None);
    assert!(bank.shared_with.is_empty() && !bank.shared_with_me);
    assert!(bank.password_label.is_empty());

    // Its password can have a name of its own, kept with it, and go back to "Password".
    assert!(owner.server_names_passwords().unwrap());
    let named = |label: &str| LoginFields {
        name: "Bank".into(),
        username: String::new(),
        url: String::new(),
        password: "own".into(),
        notes: "PIN 1234".into(),
        one_time_code: String::new(),
        fields: Vec::new(),
        description: String::new(),
        password_label: label.into(),
        tile_color: String::new(),
        tile_icon: String::new(),
        tile_image: None,
        sign_in: String::new(),
        sign_in_login: String::new(),
        related: Vec::new(),
    };
    let label = |vault: &Vault| {
        vault
            .items()
            .unwrap()
            .into_iter()
            .find(|item| item.name == "Bank")
            .unwrap()
            .password_label
    };
    owner.update_login(bank.id.clone(), named(" PIN ")).unwrap();
    assert_eq!(label(&owner), "PIN");
    owner
        .update_login(bank.id.clone(), named("Password"))
        .unwrap();
    assert_eq!(label(&owner), "");

    // Several logins' tiles at once: AWS root has a website to get an icon from, Bank none.
    let aws = owner
        .items()
        .unwrap()
        .into_iter()
        .find(|item| item.name == "AWS root")
        .unwrap();
    let jobs = owner
        .website_icon_jobs(vec![bank.id.clone(), aws.id.clone()])
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].site, "aws.amazon.com");
    assert_eq!(jobs[0].item_ids, std::slice::from_ref(&aws.id));
    assert!(jobs[0].saved.is_none());
    let png = b"\x89PNG\r\n\x1a\na drawn icon".to_vec();
    let tile_image_id = |vault: &Vault| {
        vault
            .items()
            .unwrap()
            .into_iter()
            .find(|item| item.name == "AWS root")
            .unwrap()
            .tile_image_id
    };
    assert!(matches!(
        owner.set_tile_image(aws.id.clone(), png.clone()).unwrap(),
        SaveOutcome::Saved { .. }
    ));
    assert_eq!(tile_image_id(&owner), keystead_ffi::tile_image_id(png));
    assert!(matches!(
        owner.reset_tile(aws.id.clone()).unwrap(),
        SaveOutcome::Saved { .. }
    ));
    assert_eq!(tile_image_id(&owner), "");
    // A picture of your own is drawn the same way; something else isn't one.
    assert!(keystead_ffi::tile_picture(b"not a picture".to_vec()).is_err());

    // Its history opens each version whole: the one named PIN, with its notes.
    let history = owner.history(bank.id.clone()).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|entry| entry.version)
            .collect::<Vec<_>>(),
        [3, 2, 1]
    );
    assert_eq!(history[1].changes, ["password's name"]);
    let named_version = owner.history_version(bank.id.clone(), 2).unwrap();
    assert_eq!(
        (
            named_version.name.as_str(),
            named_version.password_label.as_str(),
            named_version.password.as_str(),
            named_version.notes.as_str(),
            named_version.has_one_time_code,
        ),
        ("Bank", "PIN", "own", "PIN 1234", false)
    );
    member.sync().unwrap();
    assert_eq!(member.items().unwrap().len(), 1);
    assert_eq!(
        owner
            .share_login(bank.id.clone(), them.user_id, Role::Edit)
            .unwrap(),
        "Mo"
    );
    member.sync().unwrap();
    let shared = member
        .items()
        .unwrap()
        .into_iter()
        .find(|item| item.name == "Bank")
        .unwrap();
    assert!(shared.shared_with_me);
    assert_eq!(shared.owner.as_deref(), Some("Olivia"));
    assert_eq!(member.password(shared.id.clone()).unwrap(), "own");

    // The member edits every field; the owner sees the new version, notes included.
    let details = member.details(shared.id.clone()).unwrap();
    assert_eq!(details.notes, "PIN 1234");
    let saved = member
        .update_login(
            shared.id.clone(),
            LoginFields {
                name: "Bank (joint)".into(),
                username: "mo@example.com".into(),
                url: "https://bank.example.com".into(),
                password: "new".into(),
                notes: "PIN 5678".into(),
                one_time_code: String::new(),
                fields: Vec::new(),
                description: String::new(),
                password_label: String::new(),
                tile_color: String::new(),
                tile_icon: String::new(),
                tile_image: None,
                sign_in: String::new(),
                sign_in_login: String::new(),
                related: Vec::new(),
            },
        )
        .unwrap();
    assert!(matches!(saved, SaveOutcome::Saved { version: 5 }));
    owner.sync().unwrap();
    let edited = owner
        .items()
        .unwrap()
        .into_iter()
        .find(|item| item.id == shared.id)
        .unwrap();
    assert_eq!(
        (edited.name.as_str(), edited.username.as_str()),
        ("Bank (joint)", "mo@example.com")
    );
    assert_eq!(owner.details(shared.id.clone()).unwrap().notes, "PIN 5678");

    // Deleting it removes it for both of them.
    assert!(matches!(
        owner.delete_login(shared.id.clone()).unwrap(),
        SaveOutcome::Saved { version: 6 }
    ));
    assert!(
        owner
            .items()
            .unwrap()
            .iter()
            .all(|item| item.id != shared.id)
    );
    member.sync().unwrap();
    assert!(
        member
            .items()
            .unwrap()
            .iter()
            .all(|item| item.id != shared.id)
    );
    assert!(member.details(shared.id).is_err());

    // A login that signs in with Google, through the owner's own Google login: no password
    // is kept with it, and the Google login is offered first for linking.
    let login = |name: &str, url: &str, password: &str, sign_in: &str, linked: &str| LoginFields {
        name: name.into(),
        username: "ops@example.com".into(),
        url: url.into(),
        password: password.into(),
        notes: String::new(),
        one_time_code: String::new(),
        fields: Vec::new(),
        description: String::new(),
        password_label: String::new(),
        tile_color: String::new(),
        tile_icon: String::new(),
        tile_image: None,
        sign_in: sign_in.into(),
        sign_in_login: linked.into(),
        related: Vec::new(),
    };
    let google = owner
        .add_login(
            None,
            login(
                "Ops Google account",
                "https://accounts.google.com",
                "g00gle",
                "",
                "",
            ),
        )
        .unwrap();
    assert!(owner.server_takes_sign_in().unwrap());
    assert_eq!(
        owner
            .sign_in_candidates("google".into(), "ops@example.com".into(), String::new())
            .unwrap(),
        std::slice::from_ref(&google)
    );
    // For a code or link by email, the mailbox: logins on a mail service's site or at a
    // webmail address, not the other logins that use the address.
    owner
        .add_login(
            None,
            login(
                "Status page",
                "https://status.example.com",
                "st4tus",
                "",
                "",
            ),
        )
        .unwrap();
    let webmail = owner
        .add_login(
            None,
            login("Webmail", "https://webmail.example.com", "w3bmail", "", ""),
        )
        .unwrap();
    let gmail = owner
        .add_login(
            None,
            LoginFields {
                username: "olivia@example.com".into(),
                ..login("Olivia's Gmail", "https://mail.google.com", "gm41l", "", "")
            },
        )
        .unwrap();
    // With the address typed, only that address's mailbox; with none yet, every mail login.
    let mailboxes = |address: &str| {
        owner
            .sign_in_candidates("email".into(), address.into(), String::new())
            .unwrap()
    };
    assert_eq!(
        mailboxes("OPS@example.com "),
        [google.clone(), webmail.clone()]
    );
    assert_eq!(mailboxes(""), [gmail, google.clone(), webmail]);
    let design = owner
        .add_login(
            Some("Production".into()),
            login(
                "Design tool",
                "https://design.example.com",
                "left over",
                "google",
                &google,
            ),
        )
        .unwrap();
    let row = |vault: &Vault| {
        vault
            .items()
            .unwrap()
            .into_iter()
            .find(|item| item.id == design)
            .unwrap()
    };
    let signs_in = row(&owner);
    assert_eq!(
        (
            signs_in.sign_in.as_str(),
            signs_in.sign_in_name.as_str(),
            signs_in.sign_in_login.as_str()
        ),
        ("google", "Google", google.as_str())
    );
    assert_eq!(owner.password(design.clone()).unwrap(), "");
    // Another account is kept as typed, or by its own name if Keystead names it; History
    // says how it signs in changed.
    let url = "https://design.example.com";
    owner
        .update_login(
            design.clone(),
            login("Design tool", url, "", "other: GitHub ", ""),
        )
        .unwrap();
    assert_eq!(row(&owner).sign_in, "github");
    assert_eq!(
        owner.history(design.clone()).unwrap()[0].changes,
        ["sign-in"]
    );
    owner
        .update_login(
            design.clone(),
            login("Design tool", url, "", "other: Okta", ""),
        )
        .unwrap();
    assert_eq!(
        (
            row(&owner).sign_in.as_str(),
            row(&owner).sign_in_name.as_str()
        ),
        ("other:Okta", "Okta")
    );
    // A login can't sign in with itself.
    assert!(
        owner
            .update_login(
                design.clone(),
                login("Design tool", url, "", "email", &design)
            )
            .is_err()
    );
    owner
        .update_login(
            design.clone(),
            login("Design tool", url, "", "google", &google),
        )
        .unwrap();
    // The member sees that it's linked, but not the Google login, the owner's own.
    member.sync().unwrap();
    assert_eq!(row(&member).sign_in_login, google);
    assert!(member.items().unwrap().iter().all(|item| item.id != google));
    // Back to a password, it keeps the one given.
    owner
        .update_login(design.clone(), login("Design tool", url, "pa55", "", ""))
        .unwrap();
    assert_eq!(
        (
            row(&owner).sign_in.as_str(),
            row(&owner).sign_in_login.as_str()
        ),
        ("", "")
    );
    assert_eq!(owner.password(design.clone()).unwrap(), "pa55");

    // Related to the Google login, labelled; the member sees there's one, not what it is.
    assert!(owner.server_takes_related().unwrap());
    owner
        .update_login(
            design.clone(),
            LoginFields {
                related: vec![RelatedLogin {
                    login: google.clone(),
                    label: " Recovery email ".into(),
                }],
                ..login("Design tool", url, "pa55", "", "")
            },
        )
        .unwrap();
    let related = &row(&owner).related;
    assert_eq!(
        (related[0].login.as_str(), related[0].label.as_str()),
        (google.as_str(), "Recovery email")
    );
    member.sync().unwrap();
    assert_eq!(row(&member).related.len(), 1);
    owner
        .update_login(design.clone(), login("Design tool", url, "pa55", "", ""))
        .unwrap();
    assert!(row(&owner).related.is_empty());

    // Archived, for everyone who has it, with why; History says so. Unarchived, it's back.
    assert!(owner.server_takes_archive().unwrap());
    assert_eq!(
        owner
            .archive_logins(vec![design.clone()], " Account closed ".into())
            .unwrap(),
        1
    );
    let archived = row(&owner);
    assert!(archived.archived_at.is_some());
    assert_eq!(archived.archive_reason, "Account closed");
    assert_eq!(
        owner.history(design.clone()).unwrap()[0].changes,
        ["archived"]
    );
    member.sync().unwrap();
    assert_eq!(row(&member).archive_reason, "Account closed");
    assert_eq!(owner.unarchive_logins(vec![design.clone()]).unwrap(), 1);
    assert_eq!(row(&owner).archived_at, None);

    // Archived as a whole, Production goes to Archive for everyone; unarchived, it's back.
    let archived = |vault: &Vault| {
        archived_folders(
            vault
                .items()
                .unwrap()
                .into_iter()
                .map(|item| FolderLogin {
                    folder: item.folder,
                    archived: item.archived_at.is_some(),
                    archived_with: item.archived_with,
                })
                .collect(),
        )
    };
    assert!(archived(&owner).is_empty());
    assert!(
        owner
            .archive_folder("Production".into(), "Contract ended".into())
            .unwrap()
            > 0
    );
    assert_eq!(archived(&owner), ["Production"]);
    assert_eq!(row(&owner).archived_with.as_deref(), Some("Production"));
    member.sync().unwrap();
    assert_eq!(archived(&member), ["Production"]);
    assert!(owner.unarchive_folder("Production".into()).unwrap() > 0);
    assert!(archived(&owner).is_empty());
}

#[test]
fn an_owner_recovers_on_a_new_mac_from_the_kit() {
    let server = Server::start();
    let secret = account_secret();
    let owner = Vault::setup(
        server.profile("old-mac"),
        server.url.clone(),
        server.setup_code.clone(),
        "Olivia".into(),
        secret.clone(),
        new_device_id(),
        "Olivia's old Mac".into(),
        signer(),
    )
    .unwrap();
    owner.create_folder("Production".into()).unwrap();
    owner
        .add_login(
            Some("Production".into()),
            LoginFields {
                name: "AWS root".into(),
                username: String::new(),
                url: String::new(),
                password: "s3cret".into(),
                notes: String::new(),
                one_time_code: String::new(),
                fields: Vec::new(),
                description: String::new(),
                password_label: String::new(),
                tile_color: String::new(),
                tile_icon: String::new(),
                tile_image: None,
                sign_in: String::new(),
                sign_in_login: String::new(),
                related: Vec::new(),
            },
        )
        .unwrap();
    let identity = owner.identity().unwrap();
    assert_eq!(identity.owner_fingerprint, identity.fingerprint);

    // The kit the app prints, typed back in on a new Mac.
    let words = recovery_words(secret).unwrap();
    assert_eq!(words.split(' ').count(), 24);
    assert!(matches!(
        account_secret_from_recovery_words("not a recovery kit".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    let recovered_secret = account_secret_from_recovery_words(words.to_uppercase()).unwrap();
    let new_mac = Vault::recover(
        server.profile("new-mac"),
        server.url.clone(),
        Some(identity.owner_fingerprint.clone()),
        recovered_secret,
        new_device_id(),
        "Olivia's new Mac".into(),
        signer(),
    )
    .unwrap();
    new_mac.sync().unwrap();
    let me = new_mac.identity().unwrap();
    assert!(me.is_owner);
    assert_eq!(me.fingerprint, identity.fingerprint);
    let items = new_mac.items().unwrap();
    assert_eq!(new_mac.password(items[0].id.clone()).unwrap(), "s3cret");

    let devices = new_mac.devices().unwrap();
    assert_eq!(devices.len(), 2);
    let old = devices.iter().find(|device| !device.current).unwrap();
    assert_eq!(old.name, "Olivia's old Mac");
    new_mac.remove_device(old.device_id.clone()).unwrap();
    assert!(owner.sync().is_err(), "the old Mac is locked out");

    // Signing out tells the server and deletes the profile.
    assert_eq!(new_mac.sign_out().unwrap(), None);
    assert!(!std::path::Path::new(&server.profile("new-mac")).exists());
}

/// An owner's vault with one login, Bank, whose password is "s3cret", and the id of that
/// login, with the vault's server moved to one that takes each connection and never
/// answers, until told to let go.
struct SilentServer {
    vault: Arc<Vault>,
    bank: String,
    taken: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
    holding: std::thread::JoinHandle<()>,
}

impl SilentServer {
    fn start(server: &Server) -> Self {
        let secret = account_secret();
        let path = server.profile("owner");
        let owner = Vault::setup(
            path.clone(),
            server.url.clone(),
            server.setup_code.clone(),
            "Olivia".into(),
            secret.clone(),
            new_device_id(),
            "Test Mac".into(),
            signer(),
        )
        .unwrap();
        owner
            .add_login(
                None,
                LoginFields {
                    name: "Bank".into(),
                    username: "olivia".into(),
                    url: String::new(),
                    password: "s3cret".into(),
                    notes: String::new(),
                    one_time_code: String::new(),
                    fields: Vec::new(),
                    description: String::new(),
                    password_label: String::new(),
                    tile_color: String::new(),
                    tile_icon: String::new(),
                    tile_image: None,
                    sign_in: String::new(),
                    sign_in_login: String::new(),
                    related: Vec::new(),
                },
            )
            .unwrap();
        let bank = owner.items().unwrap()[0].id.clone();
        drop(owner);

        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let file = std::path::Path::new(&path);
        let mut profile = keystead_client::profile::Profile::load(file).unwrap();
        profile.server = format!("http://{}", silent.local_addr().unwrap());
        profile.save(file).unwrap();
        let vault = Vault::open(path, secret, signer()).unwrap();
        let (taken, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let holding = std::thread::spawn(move || {
            let (connection, _) = silent.accept().unwrap();
            taken.0.send(()).unwrap();
            release.1.recv().unwrap();
            drop(connection);
        });
        Self {
            vault,
            bank,
            taken: taken.1,
            release: release.0,
            holding,
        }
    }

    /// Runs `work` on another thread until it's waiting on the server, then copies the
    /// password, which mustn't wait for it; then lets the server go, and says whether
    /// `work` failed, as it should.
    fn copy_while<T: Send + 'static>(
        self,
        work: impl FnOnce(Arc<Vault>) -> Result<T, CoreError> + Send + 'static,
    ) -> bool {
        let working = {
            let vault = self.vault.clone();
            std::thread::spawn(move || work(vault))
        };
        self.taken.recv().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(self.vault.password(self.bank).unwrap(), "s3cret");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        self.release.send(()).unwrap();
        self.holding.join().unwrap();
        working.join().unwrap().is_err()
    }
}

/// Copying a password doesn't wait for a sync stuck on the server: the sync leaves the
/// vault free while it waits.
#[test]
fn copying_a_password_doesnt_wait_for_a_sync() {
    let server = Server::start();
    let silent = SilentServer::start(&server);
    assert!(silent.copy_while(|vault| vault.sync()));
}

/// Nor for an action that syncs first, such as changing a password: it syncs with the vault
/// free too, so copying waits at most for the action's own requests.
#[test]
fn copying_a_password_doesnt_wait_for_an_action_stuck_on_the_server() {
    let server = Server::start();
    let silent = SilentServer::start(&server);
    let bank = silent.bank.clone();
    assert!(silent.copy_while(move |vault| vault.change_password(bank, "new".into())));
}

#[test]
fn local_snapshot_never_touches_the_network_and_batched_ffi_calls_work() {
    let server = Server::start();
    let silent = SilentServer::start(&server);
    let started = std::time::Instant::now();
    let snapshot = silent.vault.local_snapshot().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert!(
        silent.taken.try_recv().is_err(),
        "local_snapshot contacted the server"
    );
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(snapshot.items[0].name, "Bank");
    assert_eq!(snapshot.identity.name, "Olivia");
    // Unblock and drop the silent listener thread cleanly.
    let _ = std::net::TcpStream::connect(snapshot.identity.server.trim_start_matches("http://"));
    silent.taken.recv().unwrap();
    silent.release.send(()).unwrap();
    silent.holding.join().unwrap();

    // Verify SyncResult.changed, batched move/tile APIs, and lock-free export_logins.
    let server = Server::start();
    let owner = Vault::setup(
        server.profile("batch-owner"),
        server.url.clone(),
        server.setup_code.clone(),
        "Olivia".into(),
        account_secret(),
        new_device_id(),
        "Test Mac".into(),
        signer(),
    )
    .unwrap();
    owner.create_folder("Alpha".into()).unwrap();
    owner.create_folder("Beta".into()).unwrap();
    let mut ids = Vec::new();
    for idx in 0..3 {
        ids.push(
            owner
                .add_login(
                    Some("Alpha".into()),
                    LoginFields {
                        name: format!("Login {idx}"),
                        username: "ops".into(),
                        url: "https://example.com".into(),
                        password: format!("pw-{idx}"),
                        notes: String::new(),
                        one_time_code: String::new(),
                        fields: Vec::new(),
                        description: String::new(),
                        password_label: String::new(),
                        tile_color: "blue".into(),
                        tile_icon: "symbol:key".into(),
                        tile_image: None,
                        sign_in: String::new(),
                        sign_in_login: String::new(),
                        related: Vec::new(),
                    },
                )
                .unwrap(),
        );
    }
    assert!(!owner.sync().unwrap().changed);
    let moved = owner.move_logins(ids.clone(), Some("Beta".into())).unwrap();
    assert_eq!(moved.moved, 3);
    let reset = owner.reset_tiles(ids).unwrap();
    assert_eq!(reset.changed, 3);
    let exported = owner
        .export_logins("correct horse battery staple".into())
        .unwrap();
    assert_eq!(exported.logins, 3);
}
