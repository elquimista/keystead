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
//! Then moving a folder into another, and an app's launch, the vault opened afresh from its
//! profile and synced, with each request the server got. A second number makes the server
//! answer each request that many milliseconds late, as a distant one does: `-- 700 60`. Pass
//! `--realistic` to include nested folders, avatars, format-8 tile icons, batched tile/move
//! writes, and concurrent `/v1/sync/wait` long-poll fan-out measurement.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use keystead_client::{
    DeviceSigner, ImportedLogin, NewAccount, ShareWith, Vault, Waited, generate_password, join,
    setup,
};
use keystead_core::api::Role;
use keystead_core::ids::{DeviceId, UserId};
use keystead_core::items::{CustomField, Details, Overview};
use keystead_core::keys::{AccountSecret, SoftwareDeviceKey};
use keystead_server::AppState;

fn valid_png(width: u32, height: u32, salt: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            ((x * 13 + y * 7 + u32::from(salt)) % 251) as u8,
            ((x * 5 + y * 17 + u32::from(salt)) % 251) as u8,
            180,
            255,
        ])
    });
    let mut cursor = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

fn main() -> anyhow::Result<()> {
    let mut numbers = Vec::new();
    let mut realistic = false;
    for arg in std::env::args().skip(1) {
        if arg == "--realistic" {
            realistic = true;
        } else {
            numbers.push(arg.parse::<u64>()?);
        }
    }
    let count: usize = numbers.first().copied().unwrap_or(1000) as usize;
    let latency: u64 = numbers.get(1).copied().unwrap_or(0);
    let root = std::env::temp_dir().join(format!("keystead-sync-bench-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let result = run(&root, count, Duration::from_millis(latency), realistic);
    std::fs::remove_dir_all(&root)?;
    result
}

/// The requests the server got, by method and path, in order.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn run(root: &Path, count: usize, latency: Duration, realistic: bool) -> anyhow::Result<()> {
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

    let tile_png = if realistic {
        let avatar = valid_png(128, 128, 1);
        alice.set_avatar(&avatar)?;
        bob.sync()?;
        bob.set_avatar(&avatar)?;
        alice.sync()?;
        Some(valid_png(64, 64, 2))
    } else {
        None
    };

    let realistic_folders = [
        None,
        Some("Production"),
        Some("Production / Databases"),
        Some("Staging"),
    ];
    let logins: Vec<ImportedLogin> = (0..count)
        .map(|index| {
            let folder = if realistic {
                realistic_folders[index % realistic_folders.len()].map(str::to_owned)
            } else {
                None
            };
            let mut overview = Overview {
                name: format!("Login {index}"),
                username: format!("user{index}@example.com"),
                url: format!("https://site{index}.example.com"),
                ..Overview::default()
            };
            let mut details = Details {
                password: if index % 2 == 0 {
                    generate_password()
                } else {
                    format!("password-{index}")
                },
                notes: String::new(),
                otp: String::new(),
                fields: Vec::new(),
            };
            if let Some(png) = &tile_png {
                if index % 2 == 0 {
                    overview.tile_image = png.clone().into();
                }
                if index % 5 == 0 {
                    overview.description = format!("Production service {index}");
                    details.fields.push(CustomField {
                        name: "API token".into(),
                        value: format!("tok-{index}"),
                    });
                }
            }
            ImportedLogin {
                folder,
                overview,
                details,
            }
        })
        .collect();
    let started = Instant::now();
    alice.import(&logins, None)?;
    println!(
        "imported {count} logins{} in {:?}",
        if realistic { " (realistic)" } else { "" },
        started.elapsed()
    );
    let ids: Vec<_> = alice.list()?.iter().map(|row| row.id).collect();

    if tile_png.is_some() {
        let new_png = valid_png(64, 64, 99);
        let batch_ids: Vec<_> = ids.iter().copied().take(100.min(ids.len())).collect();
        let updates: Vec<_> = batch_ids.iter().map(|&id| (id, new_png.clone())).collect();
        let started = Instant::now();
        let tiles = alice.set_tile_images(&updates)?;
        println!(
            "batched set_tile_images ({} items: {} changed, {} unchanged) in {:?}",
            batch_ids.len(),
            tiles.changed,
            tiles.unchanged,
            started.elapsed()
        );
        let started = Instant::now();
        let moved = alice.move_many(&batch_ids, Some("Staging"))?;
        println!(
            "batched move_many ({} items: {} moved, {} already) in {:?}",
            batch_ids.len(),
            moved.moved,
            moved.already,
            started.elapsed()
        );
    }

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

    if realistic {
        bob.will_wait_for_changes();
        bob.sync()?;
        let waiters: Vec<_> = (0..4)
            .map(|_| {
                let wait = bob.begin_wait();
                std::thread::spawn(move || wait.wait(10))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(80));
        let started = Instant::now();
        alice.edit(ids[0], "rotated-for-waiters")?;
        let mut woke = 0usize;
        for handle in waiters {
            if matches!(handle.join().expect("waiter thread")?, Waited::Changed) {
                woke += 1;
            }
        }
        println!(
            "long-poll fan-out: {woke}/4 concurrent /v1/sync/wait waiters woke in {:?}",
            started.elapsed()
        );
    }

    let started = Instant::now();
    alice.edit(ids[0], "rotated")?;
    println!(
        "Alice's edit, which syncs first, took {:?}",
        started.elapsed()
    );
    folder_moves(&mut alice, bob_identity.user_id, latency)?;
    drop(alice);
    launch(
        &root.join("alice/profile.json"),
        &alice_secret,
        alice_signer,
        latency,
    )
}

/// Moving a folder into another, alone and with three inside it, each shared with someone:
/// what the apps ask first (`folder_move`), then the move itself, with each request.
fn folder_moves(vault: &mut Vault, with: UserId, latency: Duration) -> anyhow::Result<()> {
    println!("moving a folder, the server answering {latency:?} late:");
    vault.create_folder("Bench target")?;
    for (name, inside) in [("Bench alone", 0), ("Bench holding", 3)] {
        vault.create_folder(name)?;
        vault.share_folder(name, with, Role::View)?;
        for index in 0..inside {
            vault.create_folder_inside(name, &format!("Inside {index}"), true)?;
        }
        // Past the time an action's first sync counts as fresh, as when you drag one.
        std::thread::sleep(Duration::from_millis(2100));
        HEARD.lock().unwrap().clear();
        let started = Instant::now();
        vault.folder_move(name, Some("Bench target"))?;
        let asked = std::mem::take(&mut *HEARD.lock().unwrap()).len();
        let first = started.elapsed();
        let started = Instant::now();
        // As the apps do, which sync before each action.
        vault.sync()?;
        vault.move_folder(name, Some("Bench target"))?;
        let heard = std::mem::take(&mut *HEARD.lock().unwrap());
        println!(
            "  {name}, {inside} inside: asked in {first:?}, {asked} requests; moved in {:?}, {} requests",
            started.elapsed(),
            heard.len(),
        );
    }
    Ok(())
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
