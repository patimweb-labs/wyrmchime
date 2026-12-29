//! What the server fetches from the web for its members: GIFs and previews of
//! links. Other sites see the server only, never the address of a member.
use crate::net::files::{self, Entry, Token};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ureq::http::{header, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Results come back to the hub like a message of slot 0.
pub const FOUND: u8 = 202;
const PAGE: u64 = 700_000;
const PICTURE: u64 = 5_000_000;
const GIF: u64 = 8_000_000;
/// Previews are only needed while someone looks at them.
const PREVIEW: Duration = Duration::from_secs(6 * 3600);
const RESULTS: Duration = Duration::from_secs(600);
const AGENT: &str = concat!(
    "Mozilla/5.0 (compatible; Wyrmchime/",
    env!("CARGO_PKG_VERSION"),
    ")"
);

/// A picture that lies on the server for the app to load.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Picture {
    pub token: Token,
    pub size: u64,
}
/// Preview of a link in a message.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub url: String,
    pub site: String,
    pub title: String,
    pub picture: Option<Picture>,
    /// Something to play over there.
    pub video: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Gif {
    pub id: String,
    pub picture: Picture,
}
#[derive(Serialize, Deserialize)]
pub enum Found {
    /// Slot and identity of who asked, their number for it.
    Card(u8, i64, u32, Card),
    Gifs(u8, i64, Vec<Gif>),
    /// Nothing came of it, and this person waits for an answer.
    Failed(u8, i64),
}
pub enum Task {
    Page(u8, i64, u32, String),
    Search(u8, i64, String),
    /// Sends the GIF with this number from an earlier search.
    Gif(String, Entry),
}
pub struct Web {
    tx: SyncSender<Task>,
    giphy: bool,
    pub previews: bool,
}
impl Web {
    pub fn from_env(out: impl Fn(Vec<u8>) + Send + Sync + 'static) -> Self {
        let key = std::env::var("GIPHY_API_KEY").unwrap_or_default();
        let key = key.trim().to_owned();
        let off = std::env::var("WYRMCHIME_VORSCHAU").unwrap_or_default();
        let (tx, rx) = sync_channel::<Task>(64);
        let web = Self {
            tx,
            giphy: !key.is_empty(),
            previews: !matches!(off.trim(), "0" | "nein" | "off" | "false"),
        };
        let shared = Arc::new((Mutex::new(rx), Worker::new(key), out));
        for _ in 0..3 {
            let shared = shared.clone();
            std::thread::spawn(move || loop {
                let Ok(task) = shared.0.lock().unwrap().recv() else {
                    return;
                };
                if let Some(m) = shared.1.work(task) {
                    (shared.2)(m)
                }
            });
        }
        web
    }
    /// GIFs pass through the file store.
    pub fn giphy(&self) -> bool {
        self.giphy && files::enabled()
    }
    /// Too much at once is dropped, a preview is never important.
    pub fn ask(&self, task: Task) -> bool {
        self.tx.try_send(task).is_ok()
    }
}
/// Only public addresses. Otherwise a link could make the server open pages
/// of the network at home for people outside of it. IPv4 only, because every
/// device at home may have a public IPv6 address.
#[derive(Debug)]
struct Public(DefaultResolver);
impl Resolver for Public {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut good = self.empty();
        for a in self.0.resolve(uri, config, timeout)?.iter() {
            if public(a) {
                good.push(*a)
            }
        }
        if good.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(good)
    }
}
fn public(a: &SocketAddr) -> bool {
    let IpAddr::V4(ip) = a.ip() else { return false };
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || ip.is_multicast()
        || ip == Ipv4Addr::BROADCAST
        || a == 0
        || a >= 240
        || a == 100 && (64..128).contains(&b)
        || (a, b, c) == (192, 0, 0)
        || (a, b, c) == (192, 88, 99)
        || a == 198 && (18..20).contains(&b))
}
struct Worker {
    http: ureq::Agent,
    key: String,
    /// Address and title of GIFs that were found, so nobody can send others.
    known: Mutex<VecDeque<(String, String, String)>>,
    /// Links repeat: one visit per page and some minutes is enough.
    pages: Mutex<HashMap<String, (Instant, Option<Card>)>>,
}
impl Worker {
    fn new(key: String) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .timeout_connect(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent(AGENT)
            .build();
        let resolver = Public(DefaultResolver::default());
        Self {
            http: ureq::Agent::with_parts(config, DefaultConnector::default(), resolver),
            key,
            known: Mutex::default(),
            pages: Mutex::default(),
        }
    }
    fn work(&self, task: Task) -> Option<Vec<u8>> {
        let found = match task {
            Task::Page(slot, uid, n, url) => Found::Card(slot, uid, n, self.card(&url)?),
            Task::Search(slot, uid, query) => match self.search(&query) {
                Ok(list) => Found::Gifs(slot, uid, list),
                Err(_) => Found::Failed(slot, uid),
            },
            Task::Gif(id, entry) => {
                let (slot, uid) = (entry.slot, entry.uid);
                match self.gif(&id, entry) {
                    Ok(token) => {
                        return Some([&[0, files::ARRIVED, slot][..], &token].concat());
                    }
                    Err(_) => Found::Failed(slot, uid),
                }
            }
        };
        let mut m = vec![0, FOUND];
        m.extend(serde_json::to_vec(&found).ok()?);
        Some(m)
    }
    /// Follows redirects by hand, every step has to be allowed.
    fn fetch(&self, url: &str, limit: u64) -> Result<(String, String, Vec<u8>)> {
        let mut url = url.to_owned();
        for _ in 0..5 {
            let uri: Uri = url.parse()?;
            ensure!(matches!(uri.scheme_str(), Some("http" | "https")));
            ensure!(matches!(uri.port_u16(), None | Some(80 | 443)));
            let mut answer = self
                .http
                .get(&uri)
                .header(header::ACCEPT_LANGUAGE, "de,en;q=0.7")
                .call()?;
            let head = |n| {
                let v = answer.headers().get(n)?;
                Some(v.to_str().ok()?.to_owned())
            };
            if answer.status().is_redirection() {
                let to = head(header::LOCATION).context("Location")?;
                url = join(&uri, &to).context("Location")?;
                continue;
            }
            ensure!(answer.status().is_success());
            let kind = head(header::CONTENT_TYPE)
                .unwrap_or_default()
                .to_lowercase();
            let page = kind.starts_with("text/html") || kind.starts_with("application/xhtml");
            let mut body = Vec::new();
            use std::io::Read;
            let reader = answer.body_mut().as_reader();
            let n = reader.take(limit + 1).read_to_end(&mut body)? as u64;
            // The head of a long page is enough, half a picture is not.
            ensure!(n <= limit || page, "too large");
            return Ok((url, kind, body));
        }
        bail!("redirects")
    }
    fn keep(&self, url: &str, life: Duration) -> Result<Picture> {
        let (_, kind, body) = self.fetch(url, PICTURE)?;
        ensure!(kind.starts_with("image/") && !kind.contains("svg"));
        self.store(&body, life)
    }
    fn store(&self, body: &[u8], life: Duration) -> Result<Picture> {
        let size = body.len() as u64;
        let e = Entry::new("Vorschau".into(), size, 0, 0, 0, (0, 0)).lasting(life);
        let token = files::store(e, body)?;
        Ok(Picture { token, size })
    }
    fn card(&self, url: &str) -> Option<Card> {
        {
            let mut pages = self.pages.lock().unwrap();
            pages.retain(|_, (t, _)| t.elapsed() < RESULTS);
            if let Some((_, card)) = pages.get(url) {
                return card.clone();
            }
        }
        let card = self
            .look(url)
            .ok()
            .filter(|c| !c.title.is_empty() || c.picture.is_some());
        let mut pages = self.pages.lock().unwrap();
        if pages.len() < 500 {
            pages.insert(url.into(), (Instant::now(), card.clone()));
        }
        card
    }
    fn look(&self, url: &str) -> Result<Card> {
        let host = host(url).context("host")?;
        let mut card = Card {
            url: url.to_owned(),
            site: host.trim_start_matches("www.").to_owned(),
            video: VIDEOS.iter().any(|v| belongs(&host, v)),
            ..Default::default()
        };
        let platform = PLATFORMS.iter().find(|p| belongs(&host, p.0));
        if let Some((_, name, ask)) = platform {
            card.site = (*name).into();
            let (_, _, body) = self.fetch(&format!("{ask}{}", encode(url)), PAGE)?;
            let v: serde_json::Value = serde_json::from_slice(&body)?;
            card.title = tidy(v["title"].as_str().unwrap_or_default(), 200);
            if let Some(p) = v["thumbnail_url"].as_str() {
                card.picture = self.keep(p, PREVIEW).ok();
            }
            return Ok(card);
        }
        let (last, kind, body) = self.fetch(url, PICTURE)?;
        if kind.starts_with("image/") && !kind.contains("svg") {
            card.picture = Some(self.store(&body, PREVIEW)?);
            return Ok(card);
        }
        ensure!(kind.contains("html"));
        let html = String::from_utf8_lossy(&body[..body.len().min(PAGE as usize)]);
        let about = about(&html);
        let get = |names: &[&str]| names.iter().find_map(|n| about.get(*n)).cloned();
        card.title = tidy(
            &get(&["og:title", "twitter:title", "title"]).unwrap_or_default(),
            200,
        );
        if let Some(site) = get(&["og:site_name"]) {
            // The address stays visible, a page may call itself anything.
            card.site = format!("{} · {}", tidy(&site, 40), card.site);
        }
        if let Some(p) = get(&["og:image", "og:image:url", "twitter:image"]) {
            let base: Uri = last.parse()?;
            card.picture = join(&base, &p).and_then(|p| self.keep(&p, PREVIEW).ok());
        }
        Ok(card)
    }
    fn search(&self, query: &str) -> Result<Vec<Gif>> {
        ensure!(!self.key.is_empty());
        let what = if query.is_empty() {
            "trending?".to_owned()
        } else {
            format!("search?q={}&", encode(query))
        };
        let url = format!(
            "https://api.giphy.com/v1/gifs/{what}limit=12&rating=pg-13&api_key={}",
            encode(&self.key)
        );
        let (_, _, body) = self.fetch(&url, 3_000_000)?;
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        let mut wanted = vec![];
        for g in v["data"].as_array().into_iter().flatten() {
            let link = |names: &[&str]| -> Option<String> {
                let mut found = names.iter().filter_map(|n| g["images"][*n]["url"].as_str());
                found
                    .find(|u| host(u).is_some_and(|h| belongs(&h, "giphy.com")))
                    .map(Into::into)
            };
            let small = link(&["fixed_height_small", "fixed_width_small", "preview_gif"]);
            let large = link(&["downsized", "downsized_medium", "fixed_height", "original"]);
            let (Some(id), Some(small), Some(large)) = (g["id"].as_str(), small, large) else {
                continue;
            };
            let title = tidy(g["title"].as_str().unwrap_or_default(), 60);
            let mut known = self.known.lock().unwrap();
            known.push_back((id.into(), large, title));
            if known.len() > 600 {
                known.pop_front();
            }
            wanted.push((id.to_owned(), small));
        }
        // All at once, someone is waiting.
        let list = std::thread::scope(|s| {
            let jobs: Vec<_> = wanted
                .into_iter()
                .map(|(id, url)| {
                    s.spawn(move || {
                        Some(Gif {
                            id,
                            picture: self.keep(&url, RESULTS).ok()?,
                        })
                    })
                })
                .collect();
            jobs.into_iter().filter_map(|j| j.join().ok()?).collect()
        });
        Ok(list)
    }
    fn gif(&self, id: &str, mut entry: Entry) -> Result<Token> {
        let found = {
            let known = self.known.lock().unwrap();
            known.iter().rev().find(|k| k.0 == id).cloned()
        };
        let (_, url, title) = found.context("unknown")?;
        let (_, kind, body) = self.fetch(&url, GIF)?;
        ensure!(kind.starts_with("image/"));
        entry.name = files::clean_name(&format!("{title}.gif"));
        entry.size = body.len() as u64;
        files::store(entry, &body)
    }
}
/// Sites that describe their pages on request (oEmbed).
const PLATFORMS: [(&str, &str, &str); 8] = [
    (
        "youtube.com",
        "YouTube",
        "https://www.youtube.com/oembed?format=json&url=",
    ),
    (
        "youtu.be",
        "YouTube",
        "https://www.youtube.com/oembed?format=json&url=",
    ),
    (
        "vimeo.com",
        "Vimeo",
        "https://vimeo.com/api/oembed.json?url=",
    ),
    (
        "dailymotion.com",
        "Dailymotion",
        "https://www.dailymotion.com/services/oembed?format=json&url=",
    ),
    ("tiktok.com", "TikTok", "https://www.tiktok.com/oembed?url="),
    (
        "soundcloud.com",
        "SoundCloud",
        "https://soundcloud.com/oembed?format=json&url=",
    ),
    (
        "spotify.com",
        "Spotify",
        "https://open.spotify.com/oembed?url=",
    ),
    ("reddit.com", "Reddit", "https://www.reddit.com/oembed?url="),
];
const VIDEOS: [&str; 7] = [
    "youtube.com",
    "youtu.be",
    "vimeo.com",
    "dailymotion.com",
    "tiktok.com",
    "twitch.tv",
    "soundcloud.com",
];
fn belongs(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|r| r.is_empty() || r.ends_with('.'))
}
fn host(url: &str) -> Option<String> {
    let uri: Uri = url.parse().ok()?;
    Some(uri.host()?.to_lowercase())
}
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else {
            out += &format!("%{b:02X}")
        }
    }
    out
}
fn join(base: &Uri, to: &str) -> Option<String> {
    let to = to.trim();
    let root = format!("{}://{}", base.scheme_str()?, base.authority()?);
    Some(if to.starts_with("http://") || to.starts_with("https://") {
        to.to_owned()
    } else if let Some(rest) = to.strip_prefix("//") {
        format!("{}://{rest}", base.scheme_str()?)
    } else if to.starts_with('/') {
        root + to
    } else {
        let dir = base.path().rsplit_once('/').map_or("", |p| p.0);
        format!("{root}{dir}/{to}")
    })
}
/// One line without characters that hide or reorder text.
fn tidy(s: &str, limit: usize) -> String {
    let words: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !crate::server::deceptive(*c, false))
        .collect();
    let mut out = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((i, _)) = out.char_indices().nth(limit) {
        out.truncate(i);
        out.push('…');
    }
    out
}
/// The `<meta>` tags and the title of a page. A search, not a parser: whatever
/// it finds is shown as plain text.
fn about(html: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let lower = html.to_ascii_lowercase();
    if let Some(a) = lower.find("<title") {
        if let Some(b) = lower[a..].find('>') {
            let from = a + b + 1;
            if let Some(end) = lower[from..].find("</title") {
                out.insert("title".into(), unescape(&html[from..from + end]));
            }
        }
    }
    let mut at = 0;
    while let Some(i) = lower[at..].find("<meta") {
        let from = at + i + 5;
        let mut name = None;
        let mut content = None;
        let bytes = html.as_bytes();
        let mut p = from;
        while p < bytes.len() && bytes[p] != b'>' {
            let start = p;
            while p < bytes.len() && !b"=> \t\r\n/".contains(&bytes[p]) {
                p += 1
            }
            let key = &lower[start..p];
            if p < bytes.len() && bytes[p] == b'=' {
                p += 1;
                let quote = bytes.get(p).copied().filter(|q| b"\"'".contains(q));
                p += quote.is_some() as usize;
                let start = p;
                while p < bytes.len()
                    && match quote {
                        Some(q) => bytes[p] != q,
                        None => !b"> \t\r\n".contains(&bytes[p]),
                    }
                {
                    p += 1
                }
                let value = unescape(&html[start..p]);
                p = (p + quote.is_some() as usize).min(bytes.len());
                match key {
                    "property" | "name" => name = name.or(Some(value.to_lowercase())),
                    "content" => content = Some(value),
                    _ => (),
                }
            } else {
                p += (p < bytes.len() && bytes[p] != b'>') as usize
            }
        }
        if let (Some(n), Some(c)) = (name, content) {
            out.entry(n).or_insert(c);
        }
        at = p.max(from);
    }
    out
}
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.bytes().take(10).position(|b| b == b';');
        let c = end.and_then(|e| {
            let name = &rest[1..e];
            let number = |s: &str, base| char::from_u32(u32::from_str_radix(s, base).ok()?);
            match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "auml" => Some('ä'),
                "ouml" => Some('ö'),
                "uuml" => Some('ü'),
                "Auml" => Some('Ä'),
                "Ouml" => Some('Ö'),
                "Uuml" => Some('Ü'),
                "szlig" => Some('ß'),
                _ => match name.strip_prefix('#')?.strip_prefix(['x', 'X']) {
                    Some(hex) => number(hex, 16),
                    None => number(&name[1..], 10),
                },
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}
/// The first web address in a message.
pub fn first_link(text: &str) -> Option<String> {
    let word = text
        .split_whitespace()
        .map(|w| w.trim_start_matches(['(', '<', '"']))
        .find(|w| {
            w.get(..8)
                .is_some_and(|h| h.eq_ignore_ascii_case("https://"))
                || w.get(..7)
                    .is_some_and(|h| h.eq_ignore_ascii_case("http://"))
        })?;
    let word = word.trim_end_matches(['.', ',', ';', ':', '!', '?', '>', '"', '\'']);
    let word = if word.contains('(') {
        word
    } else {
        word.trim_end_matches(')')
    };
    let uri: Uri = word.parse().ok()?;
    // A name before an @ only serves to deceive.
    (uri.host()?.contains('.') && !uri.authority()?.as_str().contains('@')).then(|| word.to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_network_is_out_of_reach() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "2003:de::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(!public(&SocketAddr::new(bad.parse().unwrap(), 80)), "{bad}");
        }
        assert!(public(&"93.184.216.34:443".parse().unwrap()));
        // The same through the whole client, by name and by number.
        let w = Worker::new(String::new());
        let own = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = own.local_addr().unwrap().port();
        own.set_nonblocking(true).unwrap();
        for url in [
            "http://127.0.0.1/",
            "http://localhost/",
            "http://2130706433/",
            "http://[::1]/",
        ] {
            assert!(w.fetch(url, 100).is_err(), "{url}");
        }
        let e = w.fetch(&format!("http://127.0.0.1:{port}/"), 100);
        assert!(e.is_err() && own.accept().is_err());
        assert!(w.fetch("file:///etc/passwd", 100).is_err());
    }
    #[test]
    fn pages_are_described() {
        let a = about(
            "<html><head><TITLE>Alt &amp; neu</title><meta charset=utf-8>\
             <meta property='og:title' content=\"Dr&#228;chen &quot;1&quot;\"/>\
             <meta content=/b.png name=og:image ><meta property=\"og:site_name\"",
        );
        assert_eq!(a["title"], "Alt & neu");
        assert_eq!(a["og:title"], "Drächen \"1\"");
        assert_eq!(a["og:image"], "/b.png");
        for broken in [
            "<meta",
            "<meta a=",
            "<meta a='ä",
            "<title>",
            "&#xffffffff;&",
            "<meta ä=ü>",
        ] {
            about(broken);
            unescape(broken);
        }
        let base: Uri = "https://a.de/x/y?z".parse().unwrap();
        for (to, full) in [
            ("/b", "https://a.de/b"),
            ("b", "https://a.de/x/b"),
            ("//c.de/b", "https://c.de/b"),
            ("http://d.de", "http://d.de"),
        ] {
            assert_eq!(join(&base, to).unwrap(), full);
        }
    }
    #[test]
    fn links_and_platforms() {
        assert_eq!(
            first_link("ä (https://a.de/b)."),
            Some("https://a.de/b".into())
        );
        assert_eq!(first_link("kein Link, http://localhost/"), None);
        assert_eq!(first_link("https://bank.de@evil.de/"), None);
        assert!(belongs("www.youtube.com", "youtube.com"));
        assert!(!belongs("notyoutube.com", "youtube.com"));
        assert_eq!(encode("a b&ü"), "a%20b%26%C3%BC");
    }
    #[test]
    #[ignore = "Uses the internet"]
    fn real_pages() {
        let dir = std::env::temp_dir().join(format!("wyrmchime-web-{}", std::process::id()));
        files::init(&dir.display().to_string()).unwrap();
        let w = Worker::new(String::new());
        for url in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://github.com/rust-lang/rust",
            "https://de.wikipedia.org/wiki/Drache_(Mythologie)",
        ] {
            let c = w.look(url).unwrap();
            println!("{c:?}");
            assert!(!c.title.is_empty() && c.picture.is_some(), "{url}");
        }
        let mut dir = dir.into_os_string();
        dir.push(".dateien");
        let _ = std::fs::remove_dir_all(dir);
    }
}
