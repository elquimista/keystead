//! How long syncing takes with many logins shared directly, against a real server on a
//! local port: a sync with nothing new, before and after sharing every login with a person
//! and then a group, and what an action that syncs first (an edit) takes then. Also
//! Password Health, the first check and the next, with half the passwords generated and
//! half short ones. Release builds only give meaningful numbers:
//!
//! ```sh
//! cargo run --release -p keystead-client --example sync_bench -- 1000
//! ```
//!
//! Then an app's launch, the vault opened afresh from its profile and synced, with each
//! request the server got. A second number makes the server answer each request that many
//! milliseconds late, as a distant one does: `-- 700 60`.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use keystead_client::{
    DeviceSigner, ImportedLogin, NewAccount, ShareWith, Vault, generate_password, join, setup,
};
use keystead_core::api::Role;
use keystead_core::ids::DeviceId;
use keystead_core::items::{Details, Overview};
use keystead_core::keys::{AccountSecret, SoftwareDeviceKey};
use keystead_server::AppState;

fn main() -> anyhow::Result<()> {
    let count: usize = std::env::args()
        .nth(1)
        .map(|count| count.parse())
        .transpose()?
        .unwrap_or(1000);
    let latency: u64 = std::env::args()
        .nth(2)
        .map(|latency| latency.parse())
        .transpose()?
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("keystead-sync-bench-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let result = run(&root, count, Duration::from_millis(latency));
    std::fs::remove_dir_all(&root)?;
    result
}

/// The requests the server got, by method and path, in order.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn run(root: &Path, count: usize, latency: Duration) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let (state, setup_code, listener) = runtime.block_on(async {
        let state = AppState::open(&root.join("server.sqlite")).await?;
        let code = state
            .pending_setup_code()
            .await?
            .ok_or_else(|| anyhow::anyhow!("no setup code"))?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        anyhow::Ok((state, code, listener))
    })?;
    let url = format!("http://{}", listener.local_addr()?);
    let router = keystead_server::router(state).layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| async move {
            HEARD
                .lock()
                .unwrap()
                .push(format!("{} {}", request.method(), request.uri().path()));
            tokio::time::sleep(latency).await;
            next.run(request).await
        },
    ));
    runtime.spawn(async move { axum::serve(listener, router).await });

    let account = |secret, signer: Arc<dyn DeviceSigner>| NewAccount {
        server: &url,
        secret,
        device_id: DeviceId::random(),
        device_name: "Bench",
        signer,
    };
    let alice_secret = AccountSecret::generate();
    let alice_signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let mut alice = setup(
        &root.join("alice/profile.json"),
        account(&alice_secret, alice_signer.clone()),
        &setup_code,
        "Alice",
    )?;
    let invite = alice.invite("Bob")?;
    let bob_secret = AccountSecret::generate();
    let mut bob = join(
        &root.join("bob/profile.json"),
        account(&bob_secret, Arc::new(SoftwareDeviceKey::generate())),
        &invite.token,
        &invite.owner_fingerprint,
        None,
    )?;
    let bob_identity = bob.whoami();
    alice.approve(bob_identity.user_id, &bob_identity.fingerprint)?;

    let logins: Vec<ImportedLogin> = (0..count)
        .map(|index| ImportedLogin {
            folder: None,
            overview: Overview {
                name: format!("Login {index}"),
                username: format!("user{index}@example.com"),
                url: format!("https://site{index}.example.com"),
                ..Overview::default()
            },
            details: Details {
                password: if index % 2 == 0 {
                    generate_password()
                } else {
                    format!("password-{index}")
                },
                notes: String::new(),
                otp: String::new(),
                fields: Vec::new(),
            },
        })
        .collect();
    let started = Instant::now();
    alice.import(&logins, None)?;
    println!("imported {count} logins in {:?}", started.elapsed());
    let ids: Vec<_> = alice.list()?.iter().map(|row| row.id).collect();

    idle_syncs(&mut alice, "Alice, nothing shared")?;

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    for round in ["first", "next"] {
        let started = Instant::now();
        let health = alice.password_health(now)?;
        println!(
            "Password Health, {round} check: {:?} ({} checked, {} to look at)",
            started.elapsed(),
            health.checked,
            health.rows.len()
        );
    }

    let started = Instant::now();
    alice.share_many_reporting(
        &ids,
        ShareWith::User(bob_identity.user_id),
        Role::View,
        &mut |_, _| {},
    )?;
    println!("shared {count} logins with Bob in {:?}", started.elapsed());
    idle_syncs(&mut alice, "Alice, each shared with Bob")?;

    alice.create_group("Ops", &[bob_identity.user_id])?;
    let started = Instant::now();
    alice.share_many_reporting(&ids, ShareWith::Group("Ops"), Role::Edit, &mut |_, _| {})?;
    println!(
        "shared {count} logins with a group in {:?}",
        started.elapsed()
    );
    idle_syncs(&mut alice, "Alice, each shared with Bob and a group")?;

    let started = Instant::now();
    let summary = bob.sync()?;
    println!(
        "Bob's first sync took {:?} ({} logins, {} refused)",
        started.elapsed(),
        summary.received,
        summary.rejected
    );
    idle_syncs(&mut bob, "Bob")?;

    let started = Instant::now();
    alice.edit(ids[0], "rotated")?;
    println!(
        "Alice's edit, which syncs first, took {:?}",
        started.elapsed()
    );
    drop(alice);
    launch(
        &root.join("alice/profile.json"),
        &alice_secret,
        alice_signer,
        latency,
    )
}

/// As an app's launch: the vault opened afresh from its profile, listed from this device's
/// copy, synced, listed again; with each request the sync made.
fn launch(
    path: &Path,
    secret: &AccountSecret,
    signer: Arc<dyn DeviceSigner>,
    latency: Duration,
) -> anyhow::Result<()> {
    println!("launch, the server answering {latency:?} late:");
    let started = Instant::now();
    let mut vault = Vault::open(path, secret, signer)?;
    // As the Mac app, which waits for changes after syncing.
    vault.will_wait_for_changes();
    println!("  opened in {:?}", started.elapsed());
    let started = Instant::now();
    let rows = vault.list()?.len();
    println!("  listed {rows} logins in {:?}", started.elapsed());
    HEARD.lock().unwrap().clear();
    let started = Instant::now();
    vault.sync()?;
    let heard = std::mem::take(&mut *HEARD.lock().unwrap());
    println!(
        "  first sync in {:?}, {} requests: {}",
        started.elapsed(),
        heard.len(),
        heard.join(", ")
    );
    let started = Instant::now();
    vault.list()?;
    println!("  listed again in {:?}", started.elapsed());
    let started = Instant::now();
    vault.sync()?;
    let heard = std::mem::take(&mut *HEARD.lock().unwrap());
    println!(
        "  next sync in {:?}, {} requests: {}",
        started.elapsed(),
        heard.len(),
        heard.join(", ")
    );
    Ok(())
}

/// Syncs three times with nothing new, and prints the fastest.
fn idle_syncs(vault: &mut Vault, who: &str) -> anyhow::Result<()> {
    let mut fastest = Duration::MAX;
    for _ in 0..3 {
        let started = Instant::now();
        vault.sync()?;
        fastest = fastest.min(started.elapsed());
    }
    println!("  sync with nothing new ({who}): {fastest:?}");
    Ok(())
}
