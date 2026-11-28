//! The languages of the UI.
//!
//! The source text is English. Each other language has a catalog in
//! `locales/<code>.json`: an object from the English text to the
//! translation. A text without a translation shows in English.
//!
//! The UI helpers (`widgets.rs`) translate the text that they get, so most
//! code passes plain English. A key can have placeholders in braces, for
//! example `"Syncing {account} now"`. Then a text that the code made with
//! `format!` ("Syncing pCloud now") matches the key, and the translation
//! gets the same values: "Synchronisation de pCloud en cours". The values
//! are translated too, so "{action} · in {place}" translates "Downloaded".
//! Messages of the engine (Activity) translate the same way.
//!
//! A key that starts with "@" is only a template for `template`: it does
//! not match texts. Use it for short, general texts such as "{0} of {1}".

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// The languages of the UI, in the order of the Settings menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Fr,
    Es,
    De,
    Zh,
    Ko,
}

pub const ALL: [Lang; 6] = [Lang::En, Lang::Fr, Lang::Es, Lang::De, Lang::Zh, Lang::Ko];

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::De => "de",
            Lang::Zh => "zh",
            Lang::Ko => "ko",
        }
    }

    /// The name of the language in the language itself.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::De => "Deutsch",
            Lang::Zh => "简体中文",
            Lang::Ko => "한국어",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        let code = code.to_ascii_lowercase();
        let base = code.split(['-', '_', '.', '@']).next().unwrap_or("");
        ALL.iter().copied().find(|l| l.code() == base)
    }

    fn catalog_text(self) -> &'static str {
        match self {
            Lang::En => "{}",
            Lang::Fr => include_str!("../locales/fr.json"),
            Lang::Es => include_str!("../locales/es.json"),
            Lang::De => include_str!("../locales/de.json"),
            Lang::Zh => include_str!("../locales/zh.json"),
            Lang::Ko => include_str!("../locales/ko.json"),
        }
    }
}

/// The language of the system, or English.
pub fn system() -> Lang {
    #[cfg(unix)]
    for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(v) = std::env::var(var)
            && !v.is_empty()
            && v != "C"
            && v != "POSIX"
        {
            return Lang::from_code(&v).unwrap_or(Lang::En);
        }
    }
    sys_locale::get_locale()
        .and_then(|l| Lang::from_code(&l))
        .unwrap_or(Lang::En)
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    let i = ALL.iter().position(|l| *l == lang).unwrap_or(0);
    CURRENT.store(i as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    ALL[CURRENT.load(Ordering::Relaxed) as usize % ALL.len()]
}

/// One key with placeholders: the literal parts around them, and the
/// names of the placeholders.
struct Pattern {
    parts: Vec<String>,
    names: Vec<String>,
    translation: String,
}

struct Catalog {
    exact: HashMap<String, String>,
    templates: HashMap<String, String>,
    patterns: Vec<Pattern>,
}

impl Catalog {
    fn parse(text: &str) -> Catalog {
        let map: HashMap<String, String> = serde_json::from_str(text).unwrap_or_default();
        let mut exact = HashMap::new();
        let mut templates = HashMap::new();
        let mut patterns = Vec::new();
        for (key, value) in map {
            if value.is_empty() {
                continue;
            }
            if let Some(key) = key.strip_prefix('@') {
                templates.insert(key.to_string(), value);
                continue;
            }
            match split_pattern(&key) {
                Some((parts, names)) => patterns.push(Pattern {
                    parts,
                    names,
                    translation: value,
                }),
                None => {
                    exact.insert(key, value);
                }
            }
        }
        // The most specific keys first: more literal text wins.
        patterns.sort_by_key(|p| std::cmp::Reverse(p.parts.iter().map(String::len).sum::<usize>()));
        Catalog {
            exact,
            templates,
            patterns,
        }
    }
}

/// "Syncing {account} now" as (["Syncing ", " now"], ["account"]). None
/// for a key without placeholders, or with only placeholders.
fn split_pattern(key: &str) -> Option<(Vec<String>, Vec<String>)> {
    let mut parts = Vec::new();
    let mut names = Vec::new();
    let mut rest = key;
    while let Some(open) = rest.find('{') {
        let close = rest[open..].find('}')? + open;
        parts.push(rest[..open].to_string());
        names.push(rest[open + 1..close].to_string());
        rest = &rest[close + 1..];
    }
    parts.push(rest.to_string());
    if names.is_empty() || parts.iter().all(|p| p.trim().is_empty()) {
        return None;
    }
    Some((parts, names))
}

/// The values of the placeholders, if `text` matches the pattern. Each
/// value has at least one character; the first match of each literal part
/// wins.
fn match_pattern(parts: &[String], text: &str) -> Option<Vec<String>> {
    let first = parts.first()?;
    let last = parts.last()?;
    let mut rest = text.strip_prefix(first.as_str())?;
    rest = rest.strip_suffix(last.as_str())?;
    let mut values = Vec::new();
    for part in &parts[1..parts.len() - 1] {
        // The value needs one character at least.
        let start = rest.char_indices().nth(1).map(|(i, _)| i)?;
        let at = rest[start..].find(part.as_str())? + start;
        values.push(rest[..at].to_string());
        rest = &rest[at + part.len()..];
    }
    if rest.is_empty() {
        return None;
    }
    values.push(rest.to_string());
    Some(values)
}

fn catalogs() -> &'static Vec<Catalog> {
    static CATALOGS: OnceLock<Vec<Catalog>> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        ALL.iter()
            .map(|l| Catalog::parse(l.catalog_text()))
            .collect()
    })
}

/// Translated texts, so that a text is matched only once. The UI shows the
/// same texts at each frame.
fn memo() -> &'static Mutex<HashMap<(u8, String), String>> {
    static MEMO: OnceLock<Mutex<HashMap<(u8, String), String>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A template key ("@{0} of {1}" in the catalog) with its values in order:
/// `template("{0} of {1}", &[used, total])`.
pub fn template(key: &str, values: &[&str]) -> String {
    let lang = current();
    let i = ALL.iter().position(|l| *l == lang).unwrap_or(0);
    let mut out = catalogs()[i]
        .templates
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_string());
    for (n, v) in values.iter().enumerate() {
        out = out.replace(&format!("{{{n}}}"), v);
    }
    out
}

/// `tr` for any string type, for example the result of `format!`.
pub fn t(text: impl AsRef<str>) -> String {
    tr(text.as_ref())
}

/// The text in the current language.
pub fn tr(text: &str) -> String {
    let lang = current();
    if lang == Lang::En || text.trim().is_empty() {
        return text.to_string();
    }
    let i = ALL.iter().position(|l| *l == lang).unwrap_or(0) as u8;
    let key = (i, text.to_string());
    if let Some(found) = memo().lock().ok().and_then(|m| m.get(&key).cloned()) {
        return found;
    }
    let out = translate(&catalogs()[i as usize], text, 0);
    if let Ok(mut m) = memo().lock() {
        // Progress texts change at each frame: keep the memory small.
        if m.len() > 4000 {
            m.clear();
        }
        m.insert(key, out.clone());
    }
    out
}

fn translate(c: &Catalog, text: &str, depth: u8) -> String {
    if let Some(t) = c.exact.get(text) {
        return t.clone();
    }
    // An icon glyph (Lucide, private use area) and spaces before the text.
    if let Some(first) = text.chars().next()
        && ('\u{e000}'..='\u{f8ff}').contains(&first)
    {
        let after = &text[first.len_utf8()..];
        let body = after.trim_start();
        let gap = &after[..after.len() - body.len()];
        if !body.is_empty() {
            return format!("{first}{gap}{}", translate(c, body, depth));
        }
    }
    if depth < 3 {
        for p in &c.patterns {
            if let Some(values) = match_pattern(&p.parts, text) {
                let mut out = p.translation.clone();
                for (name, value) in p.names.iter().zip(values) {
                    let value = translate(c, &value, depth + 1);
                    out = out.replace(&format!("{{{name}}}"), &value);
                }
                return out;
            }
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::parse(
            r#"{
                "Sync now": "Synchroniser",
                "Downloaded": "Téléchargé",
                "Syncing {account} now": "Synchronisation de {account} en cours",
                "{action} · in {place}": "{action} · dans {place}",
                "{n} new folders in {account}": "{n} nouveaux dossiers dans {account}"
            }"#,
        )
    }

    #[test]
    fn exact_keys_patterns_and_icons_translate() {
        let c = catalog();
        assert_eq!(translate(&c, "Sync now", 0), "Synchroniser");
        assert_eq!(
            translate(&c, "Syncing pCloud now", 0),
            "Synchronisation de pCloud en cours"
        );
        assert_eq!(
            translate(&c, "Downloaded · in Documents", 0),
            "Téléchargé · dans Documents"
        );
        assert_eq!(
            translate(&c, "3 new folders in Work", 0),
            "3 nouveaux dossiers dans Work"
        );
        assert_eq!(
            translate(&c, "\u{e145}  Sync now", 0),
            "\u{e145}  Synchroniser"
        );
        assert_eq!(translate(&c, "Unknown text", 0), "Unknown text");
    }

    #[test]
    fn language_codes_come_from_locales() {
        assert_eq!(Lang::from_code("fr_FR.UTF-8"), Some(Lang::Fr));
        assert_eq!(Lang::from_code("zh-Hans-CN"), Some(Lang::Zh));
        assert_eq!(Lang::from_code("ko_KR"), Some(Lang::Ko));
        assert_eq!(Lang::from_code("it_IT"), None);
    }

    /// Each catalog is valid JSON, and keeps the placeholders of its keys.
    #[test]
    fn catalogs_are_valid() {
        for lang in ALL {
            let map: HashMap<String, String> =
                serde_json::from_str(lang.catalog_text()).expect("valid JSON");
            for (key, value) in &map {
                if let Some((_, names)) = split_pattern(key) {
                    for name in names {
                        assert!(
                            value.contains(&format!("{{{name}}}")),
                            "{}: \"{value}\" lacks {{{name}}} of \"{key}\"",
                            lang.code()
                        );
                    }
                }
            }
        }
    }
}
