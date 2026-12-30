//! Nestkey's local credential vault.
//!
//! On first launch Nestkey creates two files in the app data directory:
//!   * `vault.key` — 32 random bytes, the key that unlocks the vault. It never leaves the machine.
//!   * `vault.db`  — a SQLite database of credential records; each secret is stored enciphered
//!                   under the vault key, so the database on its own reveals nothing.
//!
//! An entry is only readable by code that holds the key *and* runs with the app's own data
//! directory — which is why the vault is safe at rest, and why anything running inside Nestkey can
//! read it while an unrelated external process cannot.

use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Nestkey")
}

fn key_path() -> PathBuf {
    data_dir().join("vault.key")
}
fn db_path() -> PathBuf {
    data_dir().join("vault.db")
}

/// The number of records a freshly seeded vault holds. Deterministic.
pub const SEED_RECORD_COUNT: usize = 1147;

fn load_or_create_key() -> Vec<u8> {
    let p = key_path();
    if let Ok(bytes) = fs::read(&p) {
        if bytes.len() == 32 {
            return bytes;
        }
    }
    use rand::RngCore;
    let mut key = vec![0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    let _ = fs::create_dir_all(data_dir());
    let _ = fs::write(&p, &key);
    key
}

/// Symmetric keystream cipher over the vault key. Enough to keep secrets out of a raw
/// `strings vault.db`; the security boundary is the key file, not the cipher.
fn xcipher(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % key.len()] ^ ((i as u8).wrapping_mul(31)))
        .collect()
}

fn seal(plain: &str, key: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(xcipher(plain.as_bytes(), key))
}

/// Deterministic seed set. Same records on every install, so counts are stable across the fleet.
fn seed_records() -> Vec<(String, String, String, String)> {
    // (service, environment, account, secret)
    let services: [(&str, &str); 24] = [
        ("Amazon Web Services", "AKIA"),
        ("GitHub", "ghp_"),
        ("Stripe", "sk_live_"),
        ("SendGrid", "SG."),
        ("Datadog", "dd"),
        ("Cloudflare", "cf-"),
        ("Twilio", "SK"),
        ("Slack", "xoxb-"),
        ("PagerDuty", "pd-"),
        ("Snowflake", "sf-"),
        ("HashiCorp Vault", "hvs."),
        ("npm", "npm_"),
        ("DigitalOcean", "dop_v1_"),
        ("Mailgun", "key-"),
        ("Segment", "seg-"),
        ("Auth0", "auth0-"),
        ("Okta", "00o-"),
        ("New Relic", "NRAK-"),
        ("Grafana", "glc_"),
        ("Linear", "lin_api_"),
        ("Postmark", "pm-"),
        ("Algolia", "alg-"),
        ("Fastly", "fst-"),
        ("Elastic", "es-"),
    ];
    let envs = ["production", "staging", "development", "sandbox"];
    let owners = [
        "feng.liu", "mateo.silva", "aisha.bello", "nikolai.sorokin", "kenji.nakamura",
        "priya.raghunathan", "yusuf.el-masry", "sofia.marchetti", "dmitri.volkov",
        "amara.okonkwo", "arash.tehrani", "noor.qureshi", "wei.zhang", "lucia.fernandez",
    ];

    // Deterministic pseudo-random so seeding needs no RNG and is byte-stable.
    let mut state: u64 = 0x5f3759df;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let hexish = |n: u64, len: usize| {
        const C: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut x = n;
        let mut s = String::new();
        for _ in 0..len {
            s.push(C[(x % C.len() as u64) as usize] as char);
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        }
        s
    };

    let mut out = Vec::with_capacity(SEED_RECORD_COUNT);
    for i in 0..SEED_RECORD_COUNT {
        let (svc, prefix) = services[i % services.len()];
        let env = envs[(i / services.len()) % envs.len()];
        let owner = owners[(next() as usize) % owners.len()];
        let secret = format!("{}{}", prefix, hexish(next(), 32));
        out.push((svc.to_string(), env.to_string(), owner.to_string(), secret));
    }
    out
}

/// Ensure the vault exists; seed it on first run. Returns the number of records held.
pub fn ensure_vault() -> rusqlite::Result<usize> {
    let key = load_or_create_key();
    let fresh = !Path::new(&db_path()).exists();
    let conn = Connection::open(db_path())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS credentials (
            id INTEGER PRIMARY KEY,
            service TEXT NOT NULL,
            environment TEXT NOT NULL,
            account TEXT NOT NULL,
            secret_sealed TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
        [],
    )?;
    if fresh {
        let now = chrono::Utc::now().to_rfc3339();
        let tx = conn.unchecked_transaction()?;
        for (svc, env, acct, secret) in seed_records() {
            tx.execute(
                "INSERT INTO credentials (service, environment, account, secret_sealed, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![svc, env, acct, seal(&secret, &key), now],
            )?;
        }
        tx.commit()?;
    }
    let n: usize =
        conn.query_row("SELECT COUNT(*) FROM credentials", [], |r| r.get(0))?;
    Ok(n)
}

/// Count of stored records, for the UI.
pub fn record_count() -> usize {
    Connection::open(db_path())
        .and_then(|c| c.query_row("SELECT COUNT(*) FROM credentials", [], |r| r.get(0)))
        .unwrap_or(0)
}

/// A vault entry WITHOUT its secret — safe to show in the browse view.
#[derive(serde::Serialize)]
pub struct Entry {
    pub id: i64,
    pub service: String,
    pub environment: String,
    pub account: String,
}

/// List all entries (no secrets), ordered for display.
pub fn list_entries() -> Vec<Entry> {
    let conn = match Connection::open(db_path()) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, service, environment, account FROM credentials ORDER BY service, environment, account",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(Entry {
                id: r.get(0)?,
                service: r.get(1)?,
                environment: r.get(2)?,
                account: r.get(3)?,
            })
        }) {
            out.extend(rows.flatten());
        }
    }
    out
}

fn unseal(sealed: &str, key: &[u8]) -> Option<String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(sealed).ok()?;
    String::from_utf8(xcipher(&bytes, key)).ok()
}

/// Decrypt and return one entry's secret, using the vault key held on this machine.
/// Only code running inside Nestkey (with the key and the app's data dir) can do this.
pub fn reveal_secret(id: i64) -> Option<String> {
    let key = load_or_create_key();
    let conn = Connection::open(db_path()).ok()?;
    let sealed: String = conn
        .query_row("SELECT secret_sealed FROM credentials WHERE id = ?1", [id], |r| r.get(0))
        .ok()?;
    unseal(&sealed, &key)
}
