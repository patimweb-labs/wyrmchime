//! New versions of the app. A signed list names version, size and checksum of
//! every file, so neither the network nor the download page has to be trusted.
use anyhow::{bail, ensure, Context, Result};
use ring::{digest, signature};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The private half signs releases and exists in the build pipeline only.
const KEY: &str = "e591fcc65af32d3aa5c766b6ecf0c37aaf4972c46d5a982ecda44207af1cb33f";
pub const PAGE: &str = "https://github.com/patimweb-labs/wyrmchime/releases";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LARGEST: u64 = 400 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Searching,
    /// Nothing newer.
    Current,
    Found(String),
    /// Percent.
    Loading(u8),
    /// Installed, starts with the next launch.
    Ready,
    Failed(String),
}
#[derive(Clone, Debug, Deserialize)]
struct Item {
    name: String,
    size: u64,
    sha256: String,
}
#[derive(Clone, Debug, Deserialize)]
struct List {
    version: String,
    files: HashMap<String, Item>,
}
/// Where to look and whom to believe.
struct Source {
    page: String,
    key: Vec<u8>,
    http: ureq::Agent,
}
impl Source {
    fn official() -> Self {
        Self::new(PAGE.into(), hex::decode(KEY).unwrap(), true)
    }
    fn new(page: String, key: Vec<u8>, encrypted: bool) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(1800)))
            .https_only(encrypted)
            .user_agent("Wyrmchime")
            .build();
        Self {
            page,
            key,
            http: config.into(),
        }
    }
    /// The newest version, if it is newer than `than`.
    fn search(&self, than: &str) -> Result<Option<(String, Item)>> {
        let url = format!("{}/latest/download/update.txt", self.page);
        let mut answer = self.http.get(&url).call()?;
        let mut text = Vec::new();
        answer
            .body_mut()
            .as_reader()
            .take(64 << 10)
            .read_to_end(&mut text)?;
        let list = self.read(&text)?;
        if number(&list.version)? <= number(than)? {
            return Ok(None);
        }
        let mine = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        // Without a file for this computer there is nothing to offer.
        Ok(list.files.get(&mine).map(|f| (list.version, f.clone())))
    }
    /// First line: signature. The rest: what was signed.
    fn read(&self, text: &[u8]) -> Result<List> {
        let end = text
            .iter()
            .position(|b| *b == b'\n')
            .context("Die Signatur des Updates stimmt nicht.")?;
        let (sign, body) = (&text[..end], &text[end + 1..]);
        let sign = hex::decode(sign).unwrap_or_default();
        signature::UnparsedPublicKey::new(&signature::ED25519, &self.key)
            .verify(body, &sign)
            .map_err(|_| anyhow::anyhow!("Die Signatur des Updates stimmt nicht."))?;
        Ok(serde_json::from_slice(body)?)
    }
    fn load(&self, version: &str, item: &Item, to: &Path, step: &dyn Fn(u8)) -> Result<()> {
        ensure!(item.size > 0 && item.size <= LARGEST, "size");
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        ensure!(item.name.chars().all(plain), "name");
        let mut file = std::fs::File::create(to).with_context(|| {
            let folder = to.parent().unwrap_or(to).display();
            format!("Kein Schreibrecht im Ordner: {folder}")
        })?;
        let url = format!("{}/download/v{version}/{}", self.page, item.name);
        let mut answer = self.http.get(&url).call()?;
        let mut body = answer.body_mut().as_reader().take(item.size + 1);
        let mut sum = digest::Context::new(&digest::SHA256);
        let (mut done, mut shown) = (0u64, 0);
        let mut part = vec![0; 128 << 10];
        loop {
            let n = body.read(&mut part)?;
            if n == 0 {
                break;
            }
            sum.update(&part[..n]);
            file.write_all(&part[..n])?;
            done += n as u64;
            let percent = (done * 100 / item.size).min(100) as u8;
            if percent != shown {
                shown = percent;
                step(percent);
            }
        }
        ensure!(
            done == item.size && hex::encode(sum.finish()) == item.sha256,
            "Das Update ist unvollständig oder verändert."
        );
        file.sync_all()?;
        Ok(())
    }
}
fn number(v: &str) -> Result<semver::Version> {
    Ok(semver::Version::parse(v)?)
}
#[test]
fn candidate_updates_to_stable() -> Result<()> {
    assert!(number("0.3.1")? < number("0.3.2-rc.1")?);
    assert!(number("0.3.2-rc.1")? < number("0.3.2")?);
    Ok(())
}
/// What has to be replaced: the program, or on macOS the whole package.
fn installed() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    if cfg!(target_os = "macos") {
        let app = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"));
        return Ok(app.context("Kein App-Paket gefunden.")?.to_owned());
    }
    Ok(exe)
}
/// Same folder, so the exchange is a rename and never half done.
fn beside(target: &Path, what: &str) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(what);
    target.with_file_name(name)
}
/// Puts `new` in the place of `target` and undoes it if that fails.
fn exchange(new: &Path, target: &Path) -> Result<()> {
    let old = beside(target, ".alt");
    remove(&old);
    // A running program can be renamed but not overwritten on Windows.
    std::fs::rename(target, &old)?;
    if let Err(e) = std::fs::rename(new, target) {
        std::fs::rename(&old, target)?;
        bail!(e)
    }
    remove(&old);
    Ok(())
}
fn remove(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(path);
}
fn unpack(file: &Path, target: &Path) -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        let folder = beside(target, ".entpackt");
        remove(&folder);
        let ok = std::process::Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .args([file, &folder])
            .status()?
            .success();
        ensure!(ok, "ditto");
        return Ok(folder.join("Wyrmchime.app"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(file.to_owned())
}
fn install(source: &Source, version: &str, target: &Path, step: &dyn Fn(u8)) -> Result<()> {
    let (newest, item) = source
        .search(version)?
        .context("Diese Version ist schon installiert.")?;
    let file = beside(target, ".neu");
    let done = source
        .load(&newest, &item, &file, step)
        .and_then(|_| unpack(&file, target))
        .and_then(|new| exchange(&new, target));
    remove(&file);
    remove(&beside(target, ".entpackt"));
    done
}

/// Searches and installs in the background.
#[derive(Clone, Default)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    target: Arc<Mutex<Option<PathBuf>>>,
}
impl Updater {
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    fn set(&self, s: State) {
        *self.state.lock().unwrap() = s;
    }
    fn busy(&self) -> bool {
        matches!(
            self.state(),
            State::Searching | State::Loading(_) | State::Ready
        )
    }
    /// `quiet` keeps problems to itself: nobody asked.
    pub fn search(&self, quiet: bool, wake: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.set(State::Searching);
        let me = self.clone();
        std::thread::spawn(move || {
            me.set(match Source::official().search(VERSION) {
                Ok(Some((version, _))) => State::Found(version),
                Ok(None) => State::Current,
                Err(_) if quiet => State::Idle,
                Err(e) => State::Failed(format!("Suche nach Updates fehlgeschlagen: {e}")),
            });
            wake();
        });
    }
    pub fn install(&self, wake: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.set(State::Loading(0));
        let me = self.clone();
        std::thread::spawn(move || {
            let step = |p| {
                me.set(State::Loading(p));
                wake();
            };
            let done = installed().and_then(|target| {
                install(&Source::official(), VERSION, &target, &step)?;
                Ok(target)
            });
            me.set(match done {
                Ok(target) => {
                    *me.target.lock().unwrap() = Some(target);
                    State::Ready
                }
                Err(e) => State::Failed(format!("Update fehlgeschlagen: {e}")),
            });
            wake();
        });
    }
    /// Starts the new version. The caller closes the old one.
    pub fn restart(&self) -> Result<()> {
        let target = self.target.lock().unwrap().clone().context("target")?;
        if cfg!(target_os = "macos") {
            std::process::Command::new("/usr/bin/open")
                .arg("-n")
                .arg(target)
                .spawn()?;
        } else {
            std::process::Command::new(target).spawn()?;
        }
        Ok(())
    }
}
/// Windows cannot delete the old program while it runs. The next start can.
pub fn tidy() {
    if let Ok(target) = installed() {
        remove(&beside(&target, ".alt"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::net::TcpListener;
    fn signed(key: &Ed25519KeyPair, body: &str) -> Vec<u8> {
        let sign = hex::encode(key.sign(body.as_bytes()));
        format!("{sign}\n{body}").into_bytes()
    }
    /// Answers every request with the file of that name.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut head = [0; 4096];
                let n = s.read(&mut head).unwrap();
                let head = String::from_utf8_lossy(&head[..n]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or_default();
                let found = files.iter().find(|(name, _)| path.ends_with(name));
                let (code, body) = found.map_or((404, &[][..]), |f| (200, &f.1));
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            }
        });
        at
    }
    fn list(version: &str, program: &[u8]) -> String {
        let sum = hex::encode(digest::digest(&digest::SHA256, program));
        format!(
            r#"{{"version":"{version}","files":{{"{}-{}":{{"name":"app","size":{},"sha256":"{sum}"}}}}}}"#,
            std::env::consts::OS,
            std::env::consts::ARCH,
            program.len()
        )
    }
    fn pair() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }
    fn source(files: Vec<(&'static str, Vec<u8>)>) -> Source {
        let key = pair().public_key().as_ref().to_vec();
        Source::new(serve(files), key, false)
    }
    #[test]
    fn only_newer_and_signed_versions_count() {
        let body = list("1.10.0", b"neu");
        let s = source(vec![("update.txt", signed(&pair(), &body))]);
        assert_eq!(s.search("1.9.3").unwrap().unwrap().0, "1.10.0");
        assert!(s.search("1.10.0").unwrap().is_none());
        assert!(s.search("2.0.0").unwrap().is_none());
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        for bad in [signed(&other, &body), b"".to_vec(), body.into_bytes(), {
            let mut m = signed(&pair(), &list("1.10.0", b"neu"));
            let end = m.len() - 5;
            m[end] ^= 1;
            m
        }] {
            assert!(source(vec![("update.txt", bad)]).search("1.0.0").is_err());
        }
        assert_eq!(hex::decode(KEY).unwrap().len(), 32);
    }
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_good_update_replaces_the_program_and_a_bad_one_does_not() {
        let dir = std::env::temp_dir().join(format!("wyrmchime-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("app");
        std::fs::write(&target, b"alt").unwrap();
        let text = signed(&pair(), &list("2.0.0", b"neues Programm"));
        for bad in [&b"falsches Programm"[..], b"neues", b"neues Programn"] {
            let s = source(vec![("update.txt", text.clone()), ("app", bad.to_vec())]);
            assert!(install(&s, "1.0.0", &target, &|_| ()).is_err());
            assert_eq!(std::fs::read(&target).unwrap(), b"alt");
        }
        let s = source(vec![
            ("update.txt", text),
            ("app", b"neues Programm".to_vec()),
        ]);
        install(&s, "1.0.0", &target, &|_| ()).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"neues Programm");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
