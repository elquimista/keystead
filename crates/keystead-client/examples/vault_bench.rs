//! How long a vault with many logins takes to save, open and list, the work behind
//! unlocking and showing the list. Builds the vault offline: half the logins in a folder,
//! half your own. Pass `--realistic` to include nested folders, team avatars, groups,
//! format-8 tile icons, custom fields, and related links. Release builds only give
//! meaningful numbers:
//!
//! ```sh
//! cargo run --release -p keystead-client --example vault_bench -- 5000
//! cargo run --release -p keystead-client --example vault_bench -- 5000 --realistic
//! ```

use std::sync::Arc;
use std::time::Instant;

use keystead_client::profile::{FolderRecord, OWNER, Profile};
use keystead_client::{DeviceSigner, Vault};
use keystead_core::avatars::Avatar;
use keystead_core::directory::DirectoryEntry;
use keystead_core::ids::{DeviceId, FolderId, ItemId, UserId};
use keystead_core::items::{
    Archived, CustomField, Details, EncryptedItem, FolderInfo, ItemKeys, ItemVersion, Overview,
    Related, ShownField,
};
use keystead_core::keys::{AccountKeys, AccountSecret, FolderKey, ItemKey, SoftwareDeviceKey};

fn synthetic_png(seed: u8, payload_len: usize) -> Vec<u8> {
    // Minimal PNG header + deterministic bytes for size/base64/AEAD benchmarking.
    let mut bytes = Vec::with_capacity(payload_len.max(16));
    bytes.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    for i in 8..payload_len.max(16) {
        bytes.push(seed.wrapping_add((i as u8).wrapping_mul(31)));
    }
    bytes
}

fn main() -> anyhow::Result<()> {
    let mut count: usize = 5000;
    let mut realistic = false;
    for arg in std::env::args().skip(1) {
        if arg == "--realistic" {
            realistic = true;
        } else {
            count = arg.parse()?;
        }
    }
    let dir = std::env::temp_dir().join(format!("keystead-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("profile.json");

    let secret = AccountSecret::generate();
    let keys = AccountKeys::derive(&secret);
    let mut profile = Profile::new(
        "http://127.0.0.1:1",
        "Bench",
        OWNER,
        DeviceId::random(),
        keys.public(),
    );
    let mut me = DirectoryEntry::new(OWNER, "Bench", keys.public());
    me.approve(&keys);
    let mut directory = vec![me];

    if realistic {
        let my_avatar = Avatar::sign(&keys, OWNER, 0, 1, synthetic_png(1, 4096));
        profile.avatars.push(my_avatar);
        for member in 2..=12_i64 {
            let member_secret = AccountSecret::generate();
            let member_keys = AccountKeys::derive(&member_secret);
            let uid = UserId(member);
            let name = format!("Member {member}");
            let mut entry = DirectoryEntry::new(uid, &name, member_keys.public());
            entry.approve(&keys);
            directory.push(entry);
            let avatar = Avatar::sign(&member_keys, uid, 0, 1, synthetic_png(member as u8, 4096));
            profile.avatars.push(avatar);
        }
    }
    profile.set_directory(directory);

    let folder_names: Vec<&str> = if realistic {
        vec![
            "Production",
            "Production / Databases",
            "Production / Edge",
            "Staging",
            "Staging / APIs",
            "Finance",
            "Clients / Acme",
            "Clients / Globex",
        ]
    } else {
        vec!["Production"]
    };
    let mut folders = Vec::with_capacity(folder_names.len());
    for name in folder_names {
        let folder_id = FolderId::random();
        let folder_key = FolderKey::generate();
        profile.folders.insert(
            folder_id,
            FolderRecord {
                entries: Vec::new(),
                info: FolderInfo { name: name.into() }.seal(folder_id, &folder_key)?,
                wrapped_key: keys.public().wrap_folder_key(&folder_key, folder_id)?,
                generation: 0,
                chain: Vec::new(),
                via_group: None,
            },
        );
        folders.push((folder_id, folder_key));
    }

    let tile_pngs: Vec<Vec<u8>> = if realistic {
        (0..16_u8).map(|seed| synthetic_png(seed, 1600)).collect()
    } else {
        Vec::new()
    };

    let started = Instant::now();
    let mut prev_id: Option<ItemId> = None;
    for index in 0..count {
        let id = ItemId::random();
        let key = ItemKey::generate();
        let mut copies = ItemKeys::default();
        let in_folder = index % 2 == 0;
        let folder_slot = if in_folder {
            Some(&folders[(index / 2) % folders.len()])
        } else {
            None
        };
        if let Some((folder_id, folder_key)) = folder_slot {
            copies.folder = Some(key.seal_for_folder(id, *folder_id, folder_key));
        } else {
            copies.owner = Some(key.seal_for_owner(id, OWNER, &keys));
        }
        let mut overview = Overview {
            name: format!("Login {index}"),
            username: format!("user{index}@example.com"),
            url: format!("https://site{index}.example.com"),
            ..Overview::default()
        };
        let mut details = Details {
            password: format!("password-{index}"),
            notes: String::new(),
            otp: String::new(),
            fields: Vec::new(),
        };
        if realistic {
            if index % 5 < 3 {
                overview.tile_image = tile_pngs[index % tile_pngs.len()].clone().into();
            }
            if index % 4 == 0 {
                overview.description = format!("Service account for environment {}", index % 12);
                overview.shown_fields = vec![ShownField {
                    name: "Region".into(),
                    value: format!("us-east-{}", (index % 4) + 1),
                    at: 0,
                    unknown: Default::default(),
                }];
                details.fields = vec![CustomField {
                    name: "API key".into(),
                    value: format!("sk-bench-{index:08}"),
                }];
            }
            if index % 20 == 0 {
                overview.archived = Some(Archived {
                    at: 1_760_000_000,
                    reason: "Decommissioned".into(),
                    folder: None,
                    unknown: Default::default(),
                });
            }
            if let Some(target) = prev_id
                && index % 10 == 0
            {
                overview.related = vec![Related {
                    login: target,
                    label: "Recovery".into(),
                    unknown: Default::default(),
                }];
            }
        }
        let at = ItemVersion {
            id,
            folder_id: folder_slot.map(|(fid, _)| *fid),
            owner: folder_slot.is_none().then_some(OWNER),
            version: 1,
            author: OWNER,
        };
        let item = EncryptedItem::seal(at, &key, copies, &keys, &overview, &details)?;
        profile.items.insert(id, item);
        prev_id = Some(id);
    }
    println!(
        "{count} logins{} sealed in {:?}",
        if realistic { " (realistic)" } else { "" },
        started.elapsed()
    );

    let started = Instant::now();
    profile.save(&path)?;
    let size = std::fs::metadata(&path)?.len();
    let label_size = std::fs::metadata(dir.join("label.json"))
        .map(|m| m.len())
        .unwrap_or(0);
    let avatars_size = std::fs::metadata(dir.join("avatars.json"))
        .map(|m| m.len())
        .unwrap_or(0);
    println!(
        "saved the profile in {:?} ({:.1} MB profile, {:.1} KB avatars, {:.1} KB label)",
        started.elapsed(),
        size as f64 / 1e6,
        avatars_size as f64 / 1e3,
        label_size as f64 / 1e3,
    );

    let started = Instant::now();
    let label = Profile::account_label(&path)?;
    println!(
        "read lock-screen label in {:?} ({}, avatar {} B)",
        started.elapsed(),
        label.name,
        label.avatar.len()
    );

    let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareDeviceKey::generate());
    let started = Instant::now();
    let vault = Vault::open(&path, &secret, signer)?;
    println!("opened the vault in {:?}", started.elapsed());

    for round in 1..=3 {
        let started = Instant::now();
        let rows = vault.list()?;
        println!(
            "listed {} logins in {:?} (round {round})",
            rows.len(),
            started.elapsed()
        );
    }

    let started = Instant::now();
    let rows = vault.list()?;
    let words = ["login", "42"];
    let found = rows
        .iter()
        .filter(|row| {
            let text = format!("{} {} {}", row.name, row.username, row.url).to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .count();
    println!(
        "listed and searched in {:?} ({found} found)",
        started.elapsed()
    );

    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
