//! Languages. German is the language of the source text and also the key, so
//! messages from a server appear in the language of whoever reads them.
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock,
};

/// Columns of `assets/lang.tsv` in order.
pub const ALL: [(&str, &str); 12] = [
    ("de", "Deutsch"),
    ("en", "English"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("ro", "Română"),
    ("sv", "Svenska"),
    ("uk", "Українська"),
];
static NOW: AtomicUsize = AtomicUsize::new(0);
type Table = HashMap<&'static str, Vec<&'static str>>;
fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../../assets/lang.tsv")
            .lines()
            .map(|l| {
                let row: Vec<_> = l.split('\t').collect();
                (row[0], row)
            })
            .collect()
    })
}
/// English for everyone whose language is missing.
fn find(code: &str) -> usize {
    let code = code.get(..2).unwrap_or("").to_lowercase();
    ALL.iter().position(|l| l.0 == code).unwrap_or(1)
}
fn system() -> usize {
    find(&sys_locale::get_locale().unwrap_or_default())
}
pub fn set(code: &str) {
    let i = if code.is_empty() {
        system()
    } else {
        find(code)
    };
    NOW.store(i, Ordering::Relaxed);
}
/// Name of a language in itself.
pub fn name(code: &str) -> &'static str {
    if code.is_empty() {
        t("Wie das System")
    } else {
        ALL[find(code)].1
    }
}
/// Unknown text, such as names, stays as it is.
pub fn t(s: &str) -> &str {
    let i = NOW.load(Ordering::Relaxed);
    if i == 0 {
        return s;
    }
    table().get(s).and_then(|r| r.get(i)).map_or(s, |v| *v)
}
/// Replaces every `{}` in the translated text.
pub fn tf(s: &str, values: &[&str]) -> String {
    let mut parts = t(s).split("{}");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for (i, p) in parts.enumerate() {
        out += values.get(i).copied().unwrap_or_default();
        out += p;
    }
    out
}
/// Messages put together elsewhere: `Kamera: Text` or `#3 · Gast · stumm`.
pub fn server_text(s: &str) -> String {
    if table().contains_key(s) {
        return t(s).to_owned();
    }
    if let Some((a, b)) = s.split_once(": ") {
        if table().contains_key(a) {
            return format!("{}: {}", t(a), server_text(b));
        }
    }
    s.split(" · ").map(t).collect::<Vec<_>>().join(" · ")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_language_is_complete() {
        for (key, row) in table() {
            assert_eq!(row.len(), ALL.len(), "{key}");
            for (i, v) in row.iter().enumerate() {
                assert!(!v.trim().is_empty(), "{key}: {}", ALL[i].0);
                let holes = |s: &str| s.matches("{}").count();
                assert_eq!(holes(key), holes(v), "{key}: {v}");
            }
        }
    }
    /// Finds German text in the sources that nobody translated.
    #[test]
    fn no_text_is_forgotten() {
        let sources = [
            include_str!("mod.rs"),
            include_str!("life.rs"),
            include_str!("profiles.rs"),
            include_str!("unsent.rs"),
            include_str!("attach.rs"),
            include_str!("react.rs"),
            include_str!("../net/files.rs"),
            include_str!("panels.rs"),
            include_str!("stage.rs"),
            include_str!("widgets.rs"),
            include_str!("session.rs"),
            include_str!("sealed.rs"),
            include_str!("../server.rs"),
            include_str!("../update.rs"),
            include_str!("../net/mod.rs"),
            include_str!("../gate/mod.rs"),
            include_str!("../screen.rs"),
            include_str!("../video/camera.rs"),
            include_str!("../video/scenes.rs"),
            include_str!("../audio/mod.rs"),
            include_str!("../audio/deck.rs"),
        ];
        let mut missing = vec![];
        for src in sources {
            for l in src.lines() {
                let l = l.trim();
                let skip = ["//", "assert", "eprintln", "#[", "std::env", "ensure!(\n"];
                if skip.iter().any(|s| l.starts_with(s)) {
                    continue;
                }
                for text in l.split('"').skip(1).step_by(2) {
                    let german = text.contains(|c| "äöüßÄÖÜ".contains(c))
                        || text.contains(' ')
                            && text.starts_with(|c: char| c.is_uppercase())
                            && text.len() > 5;
                    // Text before a value from elsewhere is looked up alone.
                    let start = text.split(": {").next().unwrap_or(text);
                    let known = table().contains_key(text) || table().contains_key(start);
                    if german && !known && !IGNORED.contains(&text) {
                        missing.push(text)
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
    /// The page in the browser uses the same table.
    #[test]
    fn the_web_page_is_translated_too() {
        let src = concat!(
            include_str!("../gate/app.js"),
            include_str!("../gate/extra.js"),
            include_str!("../gate/sealed.js")
        );
        let (mut missing, mut found) = (vec![], 0);
        for (at, _) in src.match_indices("t(") {
            if src[..at].ends_with(|c: char| c.is_alphanumeric() || c == '.') {
                continue;
            }
            let mut depth = 0;
            let end = src[at..].find(|c| {
                depth += (c == '(') as i32 - (c == ')') as i32;
                c == ')' && depth == 0
            });
            let call = &src[at..at + end.unwrap()];
            for text in call.split('\'').skip(1).step_by(2) {
                if text.starts_with(|c: char| c.is_uppercase()) && text != "NotAllowedError" {
                    found += 1;
                    if !table().contains_key(text) {
                        missing.push(text)
                    }
                }
            }
        }
        assert!(found > 60, "{found}");
        assert!(missing.is_empty(), "{missing:#?}");
    }
    const IGNORED: &[&str] = &[
        "Jörg der Große",
        "Mi  ra",
        "TLS exporter",
        "Transport beendet",
        "Wyrmchime ",
        "Powered by GIPHY",
        "HTTP/1.1 {code} X\\r\\nContent-Length: {}\\r\\nConnection: close\\r\\n\\r\\n",
        "Kein App-Paket gefunden.",
        "WYRMCHIME_VERLAUF: 0–3650",
        "Schlüssel",
        "Wyrmchime {} · GPL-3.0",
        "ä https://a.de b www.c.de",
        r"C:\\Windows\\böse.exe",
        "böse.exe",
        "ü",
    ];
}
