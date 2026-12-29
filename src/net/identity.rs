// Device identities, server-local numeric IDs and durable access records.
// All policy decisions other than initial owner enrollment are in server.rs.
use super::*;
use ring::{
    rand::SystemRandom,
    signature::{self, Ed25519KeyPair, KeyPair},
};
use rusqlite::{Connection as Db, TransactionBehavior};
use std::path::PathBuf;
struct Store {
    db: Db,
    bootstrap: Option<String>,
}
static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
pub fn init(file: &str) -> Result<()> {
    let path = format!("{file}.sqlite3");
    if !std::path::Path::new(&path).exists() {
        super::save(&path, &[])?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    let db = Db::open(path)?;
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;
 CREATE TABLE IF NOT EXISTS users(id INTEGER PRIMARY KEY, key BLOB NOT NULL UNIQUE, rights INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS chat(id INTEGER PRIMARY KEY, room INTEGER NOT NULL, uid INTEGER NOT NULL, name TEXT NOT NULL, at INTEGER NOT NULL, text TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS chat_room ON chat(room,id);
 CREATE TABLE IF NOT EXISTS sealed(id INTEGER PRIMARY KEY, room INTEGER NOT NULL, at INTEGER NOT NULL, data BLOB NOT NULL);
 CREATE INDEX IF NOT EXISTS sealed_room ON sealed(room,id);
 CREATE TABLE IF NOT EXISTS log(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, uid INTEGER NOT NULL, name TEXT NOT NULL, what TEXT NOT NULL, about TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS links(id INTEGER PRIMARY KEY AUTOINCREMENT, hash BLOB NOT NULL UNIQUE, label TEXT NOT NULL, maker INTEGER NOT NULL, made INTEGER NOT NULL, ends INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS guests(uid INTEGER PRIMARY KEY, link INTEGER NOT NULL);
 CREATE UNIQUE INDEX IF NOT EXISTS one_owner ON users(rights) WHERE rights=4;")?;
    let has_owner: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE rights=4)",
        [],
        |r| r.get(0),
    )?;
    let bootstrap = if has_owner {
        None
    } else {
        let mut raw = [0; 24];
        getrandom::getrandom(&mut raw).map_err(|_| anyhow::anyhow!("RNG"))?;
        let code = format!("WC-{}", hex::encode(raw));
        eprintln!("WYRMCHIME_ADMIN_CODE={code}");
        Some(code)
    };
    ensure!(STORE.set(Mutex::new(Store { db, bootstrap })).is_ok());
    Ok(())
}
fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.get().unwrap().lock().unwrap()
}
fn key_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("WYRMCHIME_IDENTITY") {
        return Ok(path.into());
    }
    let path = PathBuf::from(
        std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" })
            .ok_or_else(|| anyhow::anyhow!("WYRMCHIME_IDENTITY fehlt"))?,
    )
    .join(".wyrmchime");
    fs::create_dir_all(&path)?;
    Ok(path.join("device.key"))
}
/// Where this device keeps what it knows about the members of a server. The
/// certificate in the invitation stands for the server.
pub fn memory_path(invite: &str) -> Result<PathBuf> {
    let invite = super::read_invite(invite)?;
    let sum = ring::digest::digest(&ring::digest::SHA256, &invite[32..]);
    let dir = key_path()?.with_file_name("keys");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{}.json", hex::encode(&sum.as_ref()[..16]))))
}
/// Replaces the file in one step. Only this user may read it.
pub fn memory_save(path: &std::path::Path, data: &[u8]) -> Result<()> {
    let new = path.with_extension("new");
    let _ = fs::remove_file(&new);
    super::save(new.to_str().ok_or_else(|| anyhow::anyhow!("path"))?, data)?;
    fs::rename(new, path)?;
    Ok(())
}
pub fn proof(binding: &[u8], path: Option<PathBuf>) -> Result<Vec<u8>> {
    let key = device(path)?;
    let mut msg = key.public_key().as_ref().to_vec();
    msg.extend_from_slice(key.sign(binding).as_ref());
    Ok(msg)
}
/// The key of this device, made on first use.
pub fn device(path: Option<PathBuf>) -> Result<Ed25519KeyPair> {
    let path = match path {
        Some(p) => p,
        None => key_path()?,
    };
    if !path.exists() {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("key generation"))?;
        super::save(
            path.to_str().ok_or_else(|| anyhow::anyhow!("path"))?,
            key.as_ref(),
        )?;
    }
    Ed25519KeyPair::from_pkcs8(&fs::read(path)?).map_err(|_| anyhow::anyhow!("device.key ungültig"))
}
pub fn verify(binding: &[u8], proof: &[u8; 96]) -> Result<i64> {
    let key = &proof[..32];
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(binding, &proof[32..])
        .map_err(|_| anyhow::anyhow!("identity"))?;
    let s = store();
    s.db.execute("INSERT OR IGNORE INTO users(key) VALUES(?1)", [key])?;
    Ok(s.db.query_row("SELECT id FROM users WHERE key=?1", [key], |r| r.get(0))?)
}
pub fn acl(uid: i64) -> i32 {
    store()
        .db
        .query_row("SELECT rights FROM users WHERE id=?1", [uid], |r| r.get(0))
        .unwrap_or(-1)
}
pub fn change(uid: i64, old: i32, new: i32) -> i32 {
    if old == 4 || new % 8 > 3 || !(0..1024).contains(&new) {
        return 0;
    }
    store()
        .db
        .execute(
            "UPDATE users SET rights=?1 WHERE id=?2 AND rights=?3",
            rusqlite::params![new, uid, old],
        )
        .unwrap_or(0) as i32
}
pub fn claim(uid: i64, supplied: &[u8]) -> i32 {
    let mut s = store();
    let Some(code) = s.bootstrap.as_ref() else {
        return 0;
    };
    if !bool::from(code.as_bytes().ct_eq(supplied)) {
        return 0;
    }
    let Ok(tx) =
        s.db.transaction_with_behavior(TransactionBehavior::Immediate)
    else {
        return 0;
    };
    if tx.execute("UPDATE users SET rights=4 WHERE id=? AND NOT EXISTS(SELECT 1 FROM users WHERE rights=4)",[uid]).ok()!=Some(1)||tx.commit().is_err(){return 0}
    s.bootstrap = None;
    eprintln!("Wyrmchime · Serverinhaber #{uid} registriert. Einmalcode verbraucht.");
    1
}

pub fn rooms() -> Result<Vec<(u8, String, i32)>> {
    let s = store();
    s.db.execute_batch("CREATE TABLE IF NOT EXISTS rooms(id INTEGER PRIMARY KEY, label TEXT UNIQUE, rank INTEGER NOT NULL)")?;
    let mut q =
        s.db.prepare("SELECT id,label,rank FROM rooms ORDER BY id")?;
    let rows = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
pub fn room_save(id: u8, label: &str, rank: i32) -> Result<()> {
    store().db.execute(
        "INSERT OR REPLACE INTO rooms VALUES(?1,?2,?3)",
        rusqlite::params![id, label, rank],
    )?;
    Ok(())
}
/// The built-in rooms come back at every start, unless a note says otherwise.
pub fn room_delete(id: u8) -> Result<()> {
    if id <= 3 {
        chat_forget(id)?;
        return room_save(id, &format!("#{id}"), -1);
    }
    let mut s = store();
    let tx = s.db.transaction()?;
    tx.execute("DELETE FROM rooms WHERE id=?1", [id])?;
    // The number may belong to a different room one day.
    tx.execute("DELETE FROM chat WHERE room=?1", [id])?;
    tx.execute("DELETE FROM sealed WHERE room=?1", [id])?;
    tx.commit()?;
    Ok(())
}

/// One message of a room: number, person, name, seconds since 1970, text.
pub type Written = (u32, i64, String, i64, String);
pub fn chat_save(room: u8, m: &Written) -> Result<()> {
    store().db.execute(
        "INSERT OR REPLACE INTO chat VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![m.0, room, m.1, m.2, m.3, m.4],
    )?;
    Ok(())
}
/// The newest messages since then, oldest first, together at most `size` bytes.
pub fn chat_read(room: u8, since: i64, count: usize, size: usize) -> Result<Vec<Written>> {
    let s = store();
    let mut q = s.db.prepare(
        "SELECT id,uid,name,at,text FROM chat WHERE room=?1 AND at>=?2 ORDER BY id DESC LIMIT ?3",
    )?;
    let rows = q.query_map(rusqlite::params![room, since, count as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?;
    let (mut out, mut used) = (vec![], 2);
    for row in rows {
        let m: Written = row?;
        used += serde_json::to_vec(&m)?.len() + 1;
        if used > size {
            break;
        }
        out.push(m)
    }
    out.reverse();
    Ok(out)
}
/// A message that only the members can open.
pub fn sealed_save(id: u32, room: u8, at: i64, data: &[u8]) -> Result<()> {
    store().db.execute(
        "INSERT OR REPLACE INTO sealed VALUES(?1,?2,?3,?4)",
        rusqlite::params![id, room, at, data],
    )?;
    Ok(())
}
/// The newest since then, oldest first.
pub fn sealed_read(room: u8, since: i64, count: usize) -> Result<Vec<(u32, Vec<u8>)>> {
    let s = store();
    let mut q = s
        .db
        .prepare("SELECT id,data FROM sealed WHERE room=?1 AND at>=?2 ORDER BY id DESC LIMIT ?3")?;
    let mut all = q
        .query_map(rusqlite::params![room, since, count as i64], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    all.reverse();
    Ok(all)
}
/// The highest number given to a stored message.
pub fn chat_last() -> u32 {
    let s = store();
    s.db.query_row("SELECT MAX(COALESCE((SELECT MAX(id) FROM chat),0),COALESCE((SELECT MAX(id) FROM sealed),0))", [], |r| r.get(0))
        .unwrap_or(0)
}
pub fn chat_expire(before: i64) -> Result<()> {
    store()
        .db
        .execute("DELETE FROM chat WHERE at<?1", [before])?;
    store()
        .db
        .execute("DELETE FROM sealed WHERE at<?1", [before])?;
    Ok(())
}
fn chat_forget(room: u8) -> Result<()> {
    store()
        .db
        .execute("DELETE FROM chat WHERE room=?1", [room])?;
    store()
        .db
        .execute("DELETE FROM sealed WHERE room=?1", [room])?;
    Ok(())
}

/// An invitation link as admins see it. The link itself is never stored.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Invite {
    pub id: i64,
    pub label: String,
    /// Seconds since 1970.
    pub ends: i64,
    pub revoked: bool,
    /// How many people came in with it.
    pub guests: i64,
}
fn hash(link: &str) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, link.as_bytes())
        .as_ref()
        .to_vec()
}
/// Makes a link. Its secret part is only known to whoever gets it now.
pub fn link_make(maker: i64, label: &str, now: i64, ends: i64) -> Result<String> {
    use base64::Engine;
    let mut raw = [0; 18];
    getrandom::getrandom(&mut raw).map_err(|_| anyhow::anyhow!("RNG"))?;
    let link = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    store().db.execute(
        "INSERT INTO links(hash,label,maker,made,ends) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![hash(&link), label, maker, now, ends],
    )?;
    Ok(link)
}
/// The newest first. Those that ended long ago are left out.
pub fn links(now: i64) -> Result<Vec<Invite>> {
    let s = store();
    let mut q = s.db.prepare(
        "SELECT id,label,ends,revoked,(SELECT COUNT(*) FROM guests WHERE link=links.id)
         FROM links WHERE ends>?1 ORDER BY id DESC LIMIT 60",
    )?;
    let all = q.query_map([now - 7 * 24 * 3600], |r| {
        Ok(Invite {
            id: r.get(0)?,
            label: r.get(1)?,
            ends: r.get(2)?,
            revoked: r.get(3)?,
            guests: r.get(4)?,
        })
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}
pub fn link_revoke(id: i64) -> Result<bool> {
    let n = store()
        .db
        .execute("UPDATE links SET revoked=1 WHERE id=?1", [id])?;
    Ok(n == 1)
}
/// Someone without a role who came with a link that is no longer valid.
pub fn lapsed(uid: i64, now: i64) -> bool {
    store()
        .db
        .query_row(
            "SELECT 1 FROM users JOIN guests ON guests.uid=users.id JOIN links ON links.id=link
             WHERE users.id=?1 AND rights%8=0 AND (revoked=1 OR ends<=?2)",
            [uid, now],
            |_| Ok(()),
        )
        .is_ok()
}
/// Login of a browser: with a valid link, or as someone who may come back.
/// Unknown keys leave no trace unless their link is good.
pub fn admit(signed: &[u8], proof: &[u8; 96], link: &str) -> Result<i64> {
    let key = &proof[..32];
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(signed, &proof[32..])
        .map_err(|_| anyhow::anyhow!("identity"))?;
    let now = crate::server::now();
    let mut s = store();
    let tx = s.db.transaction()?;
    let known: Option<(i64, i32)> = tx
        .query_row("SELECT id,rights FROM users WHERE key=?1", [key], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .ok();
    let valid: Option<i64> = tx
        .query_row(
            "SELECT id FROM links WHERE hash=?1 AND revoked=0 AND ends>?2",
            rusqlite::params![hash(link), now],
            |r| r.get(0),
        )
        .ok();
    let uid = match (known, valid) {
        (known, Some(link)) => {
            let uid = match known {
                Some((uid, _)) => uid,
                None => {
                    tx.execute("INSERT INTO users(key) VALUES(?1)", [key])?;
                    tx.last_insert_rowid()
                }
            };
            tx.execute(
                "INSERT OR REPLACE INTO guests VALUES(?1,?2)",
                rusqlite::params![uid, link],
            )?;
            uid
        }
        (Some((uid, rights)), None) => {
            let open = tx
                .query_row(
                    "SELECT 1 FROM guests JOIN links ON links.id=link
                     WHERE uid=?1 AND revoked=0 AND ends>?2",
                    [uid, now],
                    |_| Ok(()),
                )
                .is_ok();
            ensure!(rights % 8 > 0 || open, LINK_ENDED);
            uid
        }
        (None, None) if link.is_empty() => bail!(NO_LINK),
        (None, None) => bail!(LINK_ENDED),
    };
    tx.commit()?;
    Ok(uid)
}

/// Copies the whole database into an empty file.
pub fn snapshot(to: &std::path::Path) -> Result<()> {
    let to = to.to_str().context("path")?;
    store().db.execute("VACUUM INTO ?1", [to])?;
    Ok(())
}
pub fn today() -> Result<String> {
    let s = store();
    Ok(s.db.query_row("SELECT date('now','localtime')", [], |r| r.get(0))?)
}
/// Time, number and name of the person, what they did, and to whom or what.
pub type Deed = (i64, i64, String, String, String);
/// Notes are kept for 90 days.
pub fn log_add(d: &Deed) -> Result<()> {
    let mut s = store();
    let tx = s.db.transaction()?;
    tx.execute("DELETE FROM log WHERE at<?1", [d.0 - 90 * 24 * 3600])?;
    tx.execute(
        "INSERT INTO log(at,uid,name,what,about) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![d.0, d.1, d.2, d.3, d.4],
    )?;
    tx.commit()?;
    Ok(())
}
/// The newest first.
pub fn log_read() -> Result<Vec<Deed>> {
    let s = store();
    let mut q =
        s.db.prepare("SELECT at,uid,name,what,about FROM log ORDER BY id DESC LIMIT 200")?;
    let all = q.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}
