//! Password health: the logins you can change whose password is weak, used for other
//! logins too, or unchanged for over a year. Worked out on this device from the passwords
//! it can open, in memory; only when each password was last set comes from the server.

use std::collections::HashMap;

use anyhow::Result;
use keystead_core::api::{PasswordAges, Role};
use keystead_core::ids::ItemId;
use keystead_core::settings::HealthProblem;
use keystead_core::software_keys::MIN_PASSWORD;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;
use zxcvbn::{Score, zxcvbn};

use super::{Connection, ItemRow, Vault};
use crate::http::Failure;

/// A password set longer ago than this is old: a year.
pub const OLD_AFTER_SECONDS: i64 = 365 * 24 * 60 * 60;

/// A login you can change whose password needs attention.
#[derive(Debug)]
pub struct HealthRow {
    pub item_id: ItemId,
    pub name: String,
    pub username: String,
    /// Its folder, if it's in one of yours.
    pub folder: Option<String>,
    /// Easy to guess: zxcvbn estimates it falls within 10^10 guesses (a score below 3).
    pub weak: bool,
    /// The other logins you can open that have the same password, by name. Where the name
    /// alone would pass for this login's or another of them, the folder follows (or whose
    /// it is, or "no folder"), then the username if that's still not enough: "GitHub
    /// (Work)", "GitHub (no folder)".
    pub reused_with: Vec<String>,
    /// Those logins, in the same order, for showing one.
    pub reused_ids: Vec<ItemId>,
    /// When the password was set, if that's over a year ago (seconds since 1970, UTC).
    pub old_since: Option<i64>,
    /// Which of these findings you ignore for this login, on each of your devices
    /// (`Vault::ignore_health`). One you don't ignore still needs attention.
    pub ignored: Vec<HealthProblem>,
}

impl HealthRow {
    /// What it found, whether you ignore it or not.
    pub fn problems(&self) -> Vec<HealthProblem> {
        let mut problems = Vec::new();
        if self.weak {
            problems.push(HealthProblem::Weak);
        }
        if !self.reused_with.is_empty() {
            problems.push(HealthProblem::Reused);
        }
        if self.old_since.is_some() {
            problems.push(HealthProblem::Old);
        }
        problems
    }

    /// What it found that you don't ignore.
    pub fn unignored(&self) -> Vec<HealthProblem> {
        let mut problems = self.problems();
        problems.retain(|problem| !self.ignored.contains(problem));
        problems
    }
}

/// What a password health check found.
#[derive(Debug, Default)]
pub struct PasswordHealth {
    /// Logins you can change that need attention, those with most problems you don't
    /// ignore first; those whose every problem you ignore last.
    pub rows: Vec<HealthRow>,
    /// How many logins with a password you can change were checked.
    pub checked: usize,
    /// The server says when passwords were set (0.13.0 and later), so old ones can show.
    pub ages_known: bool,
    /// The findings you ignore are kept only on this device, as the server is older than
    /// 0.24.0 and doesn't keep personal settings.
    pub ignored_only_here: bool,
}

/// A password health check in three steps, so scoring passwords, the slow part, runs with
/// the vault free: `Vault::begin_health` opens the passwords, `score` scores the ones not
/// scored before at their current version and asks the server when each was set, and
/// `Vault::finish_health` puts it together and remembers the scores. Only whether each
/// password is weak is remembered, never the password. `Vault::password_health` does all
/// three.
pub struct HealthCheck {
    connection: Connection,
    connection_generation: u64,
    now: i64,
    rows: Vec<ItemRow>,
    checks: Vec<Check>,
    /// Passwords to score, with what zxcvbn compares them against, by index in `checks`;
    /// held only until scored.
    to_score: Vec<(usize, Zeroizing<String>, [String; 3])>,
    /// When each password was set; `None` inside from a server before 0.13.0.
    ages: Option<Option<HashMap<ItemId, i64>>>,
    failure: Option<anyhow::Error>,
}

/// One login with a password, in a check.
struct Check {
    row: usize,
    /// The password's digest, to find others with the same one; for this check only.
    digest: [u8; 32],
    /// Whether it's a login you can change, the only ones flagged.
    changeable: bool,
    /// A digest of the version's signature, which the score is for.
    version: [u8; 32],
    weak: Option<bool>,
}

impl HealthCheck {
    /// Scores the passwords not scored before at their version, and asks the server when
    /// each was set. Doesn't fail: what goes wrong is kept for `Vault::finish_health`.
    pub fn score(&mut self) {
        if self.ages.is_none() {
            // Servers before 0.13.0 don't say when passwords were set.
            match self
                .connection
                .call(|client| client.get::<PasswordAges>("/v1/password-ages", &[]))
            {
                Ok(Ok(ages)) => {
                    self.ages = Some(Some(
                        ages.items
                            .into_iter()
                            .filter_map(|age| Some((age.item_id, age.since?)))
                            .collect(),
                    ));
                }
                Ok(Err(Failure::Status { code: 404, .. })) => self.ages = Some(None),
                Ok(Err(error)) => self.failure = Some(error.into()),
                Err(error) => self.failure = Some(error),
            }
        }
        // Spread over the cores, at least `SCORED_TOGETHER` to a thread: the first check
        // scores every password, about 0.1 ms each, more for long ones.
        let to_score = std::mem::take(&mut self.to_score);
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .min(to_score.len().div_ceil(SCORED_TOGETHER))
            .max(1);
        let batch = to_score.len().div_ceil(threads).max(1);
        let scored: Vec<(usize, bool)> = std::thread::scope(|scope| {
            let batches: Vec<_> = to_score
                .chunks(batch)
                .map(|batch| {
                    scope.spawn(move || {
                        batch
                            .iter()
                            .map(|(check, password, inputs)| (*check, weak(password, inputs)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            batches
                .into_iter()
                .flat_map(|batch| batch.join().expect("scoring a password doesn't panic"))
                .collect()
        });
        for (check, weak) in scored {
            self.checks[check].weak = Some(weak);
        }
    }
}

/// The fewest passwords scored on a thread of their own.
const SCORED_TOGETHER: usize = 64;

/// Whether zxcvbn estimates a password falls within 10^10 guesses (a score below 3), given
/// the login's name, username and address, which it shouldn't be made of.
fn weak(password: &str, inputs: &[String; 3]) -> bool {
    let inputs = [inputs[0].as_str(), inputs[1].as_str(), inputs[2].as_str()];
    !matches!(
        zxcvbn(password, &inputs).score(),
        Score::Three | Score::Four
    )
}

/// What's wrong with `password` for protecting a device's keys on its own, on one without a
/// security chip, or None: too short, or one zxcvbn estimates falls within 10^10 guesses.
/// Someone with a copy of the disk can guess as long as they like.
pub fn device_password_problem(password: &str) -> Option<String> {
    if password.chars().count() < MIN_PASSWORD {
        return Some(format!("Use at least {MIN_PASSWORD} characters."));
    }
    (zxcvbn(password, &["keystead"]).score() != Score::Four).then(|| {
        "That's too easy to guess. Add a few unrelated words, or let Keystead make one.".to_owned()
    })
}

/// How each of `members`, logins with the same password, is named to the others: by its
/// name, told apart where another of them has it too (see `HealthRow::reused_with`). The same
/// for each of them, so worked out once per password, by name, however many share it.
fn reused_labels(rows: &[ItemRow], members: &[usize]) -> HashMap<usize, String> {
    let place = |row: &ItemRow| {
        row.folder.clone().unwrap_or_else(|| match &row.owner {
            Some(owner) => format!("from {owner}"),
            None => "no folder".to_owned(),
        })
    };
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut by_name_and_place: HashMap<(String, String), usize> = HashMap::new();
    for &member in members {
        let row = &rows[member];
        let name = row.name.to_lowercase();
        *by_name.entry(name.clone()).or_default() += 1;
        *by_name_and_place.entry((name, place(row))).or_default() += 1;
    }
    members
        .iter()
        .map(|&member| {
            let row = &rows[member];
            let name = row.name.to_lowercase();
            if by_name[&name] == 1 {
                return (member, row.name.clone());
            }
            let place = place(row);
            let mut detail = vec![place.clone()];
            if !row.username.is_empty() && by_name_and_place[&(name, place)] > 1 {
                detail.push(row.username.clone());
            }
            (member, format!("{} ({})", row.name, detail.join(", ")))
        })
        .collect()
}

impl Vault {
    /// Checks the passwords of the logins you can change, as of `now` (seconds since 1970):
    /// weak ones, ones that other logins you can open share, and ones set over a year ago.
    /// Passwords are opened in memory only, and nothing about them is kept but whether
    /// each is weak.
    pub fn password_health(&mut self, now: i64) -> Result<PasswordHealth> {
        let mut check = self.begin_health(now)?;
        check.score();
        self.finish_health(check)
    }

    /// Starts a password health check: opens every password you can, each folder's key
    /// once, and sets aside the ones to score (see `HealthCheck`).
    pub fn begin_health(&mut self, now: i64) -> Result<HealthCheck> {
        let rows = self.list()?;
        let mut checks = Vec::new();
        let mut to_score = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let Ok(item) = self.live_item(row.id) else {
                continue;
            };
            // One saved by a newer app can't be opened here; it's left out.
            let Ok(key) = self.item_key(item) else {
                continue;
            };
            let Ok(details) = item.open_details(&key) else {
                continue;
            };
            if details.password.is_empty() {
                continue;
            }
            // An archived login's password is no longer used, so it isn't listed or scored;
            // another login with the same one still counts it as reused.
            let changeable = row.role >= Role::Edit && row.archived_at.is_none();
            let version: [u8; 32] = Sha256::digest(item.signature.as_slice()).into();
            let weak = self
                .health_scores
                .get(&row.id)
                .filter(|(scored, _)| *scored == version)
                .map(|&(_, weak)| weak);
            if changeable && weak.is_none() {
                let inputs = [row.name.clone(), row.username.clone(), row.url.clone()];
                to_score.push((
                    checks.len(),
                    Zeroizing::new(details.password.clone()),
                    inputs,
                ));
            }
            checks.push(Check {
                row: index,
                digest: Sha256::digest(details.password.as_bytes()).into(),
                changeable,
                version,
                weak,
            });
        }
        Ok(HealthCheck {
            connection: self.connection.clone(),
            connection_generation: self.connection.generation,
            now,
            rows,
            checks,
            to_score,
            ages: None,
            failure: None,
        })
    }

    /// Finishes a password health check: what needs attention, those with most problems
    /// first. Remembers the scores, for the next check.
    pub fn finish_health(&mut self, mut check: HealthCheck) -> Result<PasswordHealth> {
        // In case it wasn't scored with the vault free.
        check.score();
        let HealthCheck {
            connection,
            connection_generation,
            now,
            rows,
            checks,
            ages,
            failure,
            ..
        } = check;
        if self.connection.generation == connection_generation {
            self.connection = connection;
        }
        if let Some(error) = failure {
            return Err(error);
        }
        let ages = ages.flatten();
        // Logins by password, as a digest held only for this check, and how each one with
        // a password another shares is named to the others.
        let mut by_password: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
        for check in &checks {
            by_password.entry(check.digest).or_default().push(check.row);
        }
        // Sort each reused-password group once (`O(K log K)` total instead of `O(K^2 log K)`).
        let mut sorted_reused: HashMap<[u8; 32], Vec<(usize, String, ItemId)>> = HashMap::new();
        for (&digest, members) in &by_password {
            if members.len() > 1 {
                let mut labels = reused_labels(&rows, members);
                let mut group: Vec<(usize, String, ItemId)> = members
                    .iter()
                    .map(|&member| {
                        let label = labels.remove(&member).unwrap_or_default();
                        (member, label, rows[member].id)
                    })
                    .collect();
                group.sort_by(|a, b| a.1.cmp(&b.1));
                sorted_reused.insert(digest, group);
            }
        }

        let mut ignores = self.settings().health_ignored;
        let mut health = PasswordHealth {
            ages_known: ages.is_some(),
            ignored_only_here: self.settings_only_here(),
            ..PasswordHealth::default()
        };
        for check in checks.iter().filter(|check| check.changeable) {
            let index = check.row;
            let row = &rows[index];
            let weak = check.weak.unwrap_or(false);
            self.health_scores.insert(row.id, (check.version, weak));
            health.checked += 1;
            let (reused_with, reused_ids): (Vec<String>, Vec<ItemId>) =
                match sorted_reused.get(&check.digest) {
                    Some(group) => group
                        .iter()
                        .filter(|(other, ..)| *other != index)
                        .map(|(_, label, id)| (label.clone(), *id))
                        .unzip(),
                    None => (Vec::new(), Vec::new()),
                };
            let old_since = ages
                .as_ref()
                .and_then(|ages| ages.get(&row.id).copied())
                .filter(|&since| now - since > OLD_AFTER_SECONDS);
            if weak || !reused_with.is_empty() || old_since.is_some() {
                let mut row = HealthRow {
                    item_id: row.id,
                    name: row.name.clone(),
                    username: row.username.clone(),
                    folder: row.folder.clone(),
                    weak,
                    reused_with,
                    reused_ids,
                    old_since,
                    ignored: Vec::new(),
                };
                if let Some(ignored) = ignores.remove(&row.item_id) {
                    row.ignored = row
                        .problems()
                        .into_iter()
                        .filter(|problem| ignored.contains(problem))
                        .collect();
                }
                health.rows.push(row);
            }
        }
        health.rows.sort_by_cached_key(|row| {
            (
                std::cmp::Reverse(row.unignored().len()),
                row.name.to_lowercase(),
            )
        });
        Ok(health)
    }
}
