//! Copies of what the server cannot do without: invitation, private key and
//! database. One a day stays beside them, one with a password can be taken away.
use crate::net::identity;
use anyhow::{bail, ensure, Context, Result};
use ring::{aead, pbkdf2};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAGIC: &[u8; 8] = b"WYRMBAK1";
const ROUNDS: u32 = 600_000;
/// Endings of the three files, in the order they are stored.
const PARTS: [&str; 3] = ["", ".key", ".sqlite3"];
pub const SHORTEST: usize = 10;

fn beside(file: &str, end: &str) -> PathBuf {
    PathBuf::from(format!("{file}{end}"))
}
fn private(path: &Path, data: &[u8]) -> Result<()> {
    crate::net::save(path.to_str().context("path")?, data)
}
/// The database is copied by SQLite itself, so it is complete at any time.
fn collect(file: &str) -> Result<Vec<Vec<u8>>> {
    let copy = beside(file, ".kopie");
    let _ = std::fs::remove_file(&copy);
    // Created first, so nobody else can read it in between.
    private(&copy, &[])?;
    let db = identity::snapshot(&copy).and_then(|_| Ok(std::fs::read(&copy)?));
    let _ = std::fs::remove_file(&copy);
    Ok(vec![
        std::fs::read(file)?,
        std::fs::read(beside(file, ".key"))?,
        db?,
    ])
}
/// Makes today's copy if there is none, and keeps the newest `count`.
fn daily(file: &str, count: usize) -> Result<()> {
    let folder = beside(file, ".sicherungen");
    std::fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
    }
    let today = folder.join(identity::today()?);
    if !today.exists() {
        // Under another name until everything is there.
        let part = folder.join("unfertig");
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir(&part)?;
        let name = Path::new(file).file_name().context("name")?;
        let name = name.to_str().context("name")?;
        for (end, data) in PARTS.iter().zip(collect(file)?) {
            private(&part.join(format!("{name}{end}")), &data)?;
        }
        std::fs::rename(part, &today)?;
    }
    let mut old: Vec<_> = std::fs::read_dir(&folder)?
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.len() == 10 && n.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        })
        .map(|e| e.path())
        .collect();
    old.sort();
    for path in &old[..old.len().saturating_sub(count)] {
        std::fs::remove_dir_all(path)?;
    }
    Ok(())
}
/// Looks every hour whether a new day has begun.
pub fn start(file: &str) -> Result<()> {
    let count = match std::env::var("WYRMCHIME_SICHERUNGEN") {
        Ok(n) => n.parse()?,
        Err(_) => 7,
    };
    if count > 0 {
        let file = file.to_owned();
        std::thread::spawn(move || loop {
            if let Err(e) = daily(&file, count) {
                eprintln!("Sicherung: {e:#}")
            }
            std::thread::sleep(Duration::from_secs(3600));
        });
    }
    Ok(())
}
fn key(password: &str, salt: &[u8]) -> aead::LessSafeKey {
    let mut key = [0; 32];
    let rounds = NonZeroU32::new(ROUNDS).unwrap();
    let kind = pbkdf2::PBKDF2_HMAC_SHA256;
    pbkdf2::derive(kind, rounds, salt, password.as_bytes(), &mut key);
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &key).unwrap())
}
fn seal(parts: &[Vec<u8>], password: &str) -> Result<Vec<u8>> {
    // Fresh for every copy, so the key is used once and the nonce can be fixed.
    let mut salt = [0; 32];
    getrandom::getrandom(&mut salt).map_err(|_| anyhow::anyhow!("RNG"))?;
    let mut data = vec![];
    for p in parts {
        data.extend((p.len() as u64).to_be_bytes());
        data.extend(p);
    }
    let nonce = aead::Nonce::assume_unique_for_key([0; 12]);
    key(password, &salt)
        .seal_in_place_append_tag(nonce, aead::Aad::from(MAGIC), &mut data)
        .map_err(|_| anyhow::anyhow!("AES"))?;
    Ok([&MAGIC[..], &salt, &data].concat())
}
fn unseal(sealed: &[u8], password: &str) -> Result<Vec<Vec<u8>>> {
    let rest = sealed
        .strip_prefix(MAGIC)
        .filter(|r| r.len() > 32)
        .context("Das ist keine Sicherung von Wyrmchime.")?;
    let (salt, data) = rest.split_at(32);
    let mut data = data.to_vec();
    let nonce = aead::Nonce::assume_unique_for_key([0; 12]);
    let mut open = &*key(password, salt)
        .open_in_place(nonce, aead::Aad::from(MAGIC), &mut data)
        .map_err(|_| anyhow::anyhow!("Falsches Passwort oder beschädigte Sicherung."))?;
    let mut parts = vec![];
    while !open.is_empty() {
        let (size, rest) = open.split_at_checked(8).context("size")?;
        let size = u64::from_be_bytes(size.try_into()?) as usize;
        let (part, rest) = rest.split_at_checked(size).context("size")?;
        parts.push(part.to_vec());
        open = rest;
    }
    ensure!(parts.len() == PARTS.len(), "parts");
    Ok(parts)
}
/// Everything in one encrypted file.
pub fn pack(file: &str, password: &str) -> Result<Vec<u8>> {
    seal(&collect(file)?, password)
}
/// Unpacks such a file as a new server. Never overwrites anything.
pub fn restore(from: &str, file: &str) -> Result<()> {
    let sealed = std::fs::read(from).with_context(|| from.to_owned())?;
    for end in PARTS {
        let path = beside(file, end);
        if path.exists() {
            bail!("{} gibt es schon.", path.display())
        }
    }
    let password = match std::env::var("WYRMCHIME_PASSWORT") {
        Ok(p) => p,
        Err(_) => {
            eprint!("Passwort der Sicherung: ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim_end_matches(['\r', '\n']).to_owned()
        }
    };
    for (end, data) in PARTS.iter().zip(unseal(&sealed, &password)?) {
        private(&beside(file, end), &data)?;
    }
    eprintln!("Wiederhergestellt: {file}");
    Ok(())
}
#[test]
fn a_sealed_copy_opens_only_with_its_password() {
    let parts = vec![b"einladung".to_vec(), vec![], vec![7; 5000]];
    let sealed = seal(&parts, "richtig langes Wort").unwrap();
    assert!(!sealed.windows(9).any(|w| w == b"einladung"));
    assert_eq!(unseal(&sealed, "richtig langes Wort").unwrap(), parts);
    assert!(unseal(&sealed, "falsch").is_err());
    let mut bad = sealed.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(unseal(&bad, "richtig langes Wort").is_err());
    assert!(unseal(b"etwas anderes", "x").is_err());
}
