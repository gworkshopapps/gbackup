// "And how hear we every man in our own tongue, wherein we were born?" Acts 2:8 (KJV)
//! Language packs for the interface text, in the same form the other
//! GWorkshop apps use: `lang/<code>.json` is {English: translated}, embedded at
//! build time. The keys are the English strings themselves, so English needs
//! no pack and a string with no translation yet simply shows in English.
//!
//! Text is translated where it is shown (`tr`). A sentence built with numbers
//! or names in it, such as "Restored 12 files (3.4 MB) to /Volumes/Drive.", is
//! matched back to its pattern "Restored {} files ({}) to {}." and the pieces
//! are placed into the translated pattern.

use std::collections::HashMap;
use std::sync::RwLock;

/// (code, name in its own language, the embedded pack)
pub const LANGS: [(&str, &str, &str); 13] = [
    ("en", "English", ""),
    ("es", "Español", include_str!("../lang/es.json")),
    ("de", "Deutsch", include_str!("../lang/de.json")),
    ("fr", "Français", include_str!("../lang/fr.json")),
    ("it", "Italiano", include_str!("../lang/it.json")),
    ("pt", "Português", include_str!("../lang/pt.json")),
    ("nl", "Nederlands", include_str!("../lang/nl.json")),
    ("pl", "Polski", include_str!("../lang/pl.json")),
    ("tr", "Türkçe", include_str!("../lang/tr.json")),
    ("ja", "日本語", include_str!("../lang/ja.json")),
    ("zh", "中文", include_str!("../lang/zh.json")),
    ("ko", "한국어", include_str!("../lang/ko.json")),
    ("vi", "Tiếng Việt", include_str!("../lang/vi.json")),
];

struct Pack {
    code: &'static str,
    map: HashMap<String, String>,
    /// Keys containing `{}`, split into their fixed pieces, most fixed text first.
    patterns: Vec<(Vec<String>, String)>,
    /// Sentences already worked out, so matching is not repeated every frame.
    cache: HashMap<String, String>,
}

static PACK: RwLock<Option<Pack>> = RwLock::new(None);

/// The code of the language in use.
pub fn current() -> &'static str {
    PACK.read().ok().and_then(|p| p.as_ref().map(|p| p.code)).unwrap_or("en")
}

/// The language this computer is set to, if there is a pack for it.
pub fn system_language() -> &'static str {
    let locale = sys_locale::get_locale().unwrap_or_default().to_lowercase();
    let code = locale.split(['-', '_']).next().unwrap_or("en").to_string();
    LANGS.iter().map(|(c, _, _)| *c).find(|c| *c == code).unwrap_or("en")
}

/// Switch language. An unknown code, or "en", means English.
pub fn set(code: &str) {
    let Some((code, _, json)) = LANGS.iter().find(|(c, _, _)| *c == code) else { return };
    let mut pack = None;
    if !json.is_empty() {
        if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(json) {
            let mut patterns: Vec<(Vec<String>, String)> = map
                .iter()
                .filter(|(k, _)| k.contains("{}"))
                .map(|(k, v)| (k.split("{}").map(str::to_string).collect(), v.clone()))
                .collect();
            let fixed = |p: &Vec<String>| p.iter().map(String::len).sum::<usize>();
            // Most fixed text first; the same order every time for equal ones.
            patterns.sort_by(|a, b| fixed(&b.0).cmp(&fixed(&a.0)).then_with(|| a.0.cmp(&b.0)));
            pack = Some(Pack { code, map, patterns, cache: HashMap::new() });
        }
    }
    if let Ok(mut p) = PACK.write() {
        *p = pack;
    }
}

/// `text` in the current language. English, and anything with no
/// translation, comes back unchanged.
pub fn tr(text: impl AsRef<str>) -> String {
    let text = text.as_ref();
    if text.is_empty() {
        return String::new();
    }
    {
        let Ok(guard) = PACK.read() else { return text.to_string() };
        let Some(pack) = guard.as_ref() else { return text.to_string() };
        if let Some(v) = pack.map.get(text) {
            return v.clone();
        }
        if let Some(v) = pack.cache.get(text) {
            return v.clone();
        }
    }
    let out = translate_sentence(text);
    if let Ok(mut guard) = PACK.write() {
        if let Some(pack) = guard.as_mut() {
            if pack.cache.len() > 4000 {
                pack.cache.clear();
            }
            pack.cache.insert(text.to_string(), out.clone());
        }
    }
    out
}

/// A sentence with values in it, in the current language: `pattern` is
/// translated and the values are then put in exactly as given. This is the
/// way to show anything that holds a name, a path or an error: those are
/// never looked at, matched or changed.
pub fn tf(pattern: &str, args: &[&str]) -> String {
    let translated = PACK.read().ok().and_then(|g| g.as_ref().and_then(|p| p.map.get(pattern).cloned())).unwrap_or_else(|| pattern.to_string());
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    fill(&translated, &args)
}

/// Match a finished sentence back to a pattern and rebuild it translated.
fn translate_sentence(text: &str) -> String {
    let found = {
        let Ok(guard) = PACK.read() else { return text.to_string() };
        let Some(pack) = guard.as_ref() else { return text.to_string() };
        pack.patterns.iter().find_map(|(pieces, translated)| capture(text, pieces).filter(|args| trusted(pieces, args)).map(|args| (translated.clone(), args)))
    };
    let Some((translated, args)) = found else { return text.to_string() };
    // The pieces that were filled in may themselves be phrases ("37 min ago").
    let args: Vec<String> = args.iter().map(|a| lookup(a)).collect();
    fill(&translated, &args)
}

/// Whether a match may be believed. A pattern with little fixed text
/// ("{} of {}", "{} files") fits far too much, including people's own folder
/// names ("Lord of the Rings", "Tax files"): it only counts when every value
/// in it starts with a digit, as GBackup's own counts and sizes do.
fn trusted(pieces: &[String], args: &[&str]) -> bool {
    let letters = pieces.iter().map(|p| p.chars().filter(|c| c.is_alphabetic()).count()).sum::<usize>();
    letters >= 12 || args.iter().all(|a| a.trim_start().starts_with(|c: char| c.is_ascii_digit()))
}

/// A filled-in piece, translated only when it is one of GBackup's own short
/// phrases with numbers in it ("3 min ago", "1.5 MB"). Anything else (a name,
/// a path, an error from the system) is left exactly as it is.
fn lookup(piece: &str) -> String {
    if piece.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return piece.to_string();
    }
    let found = {
        let Ok(guard) = PACK.read() else { return piece.to_string() };
        let Some(pack) = guard.as_ref() else { return piece.to_string() };
        if !piece.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
            // A whole known phrase with no values in it ("just now", "never").
            return pack.map.get(piece).filter(|_| !piece.contains(['/', '\\'])).cloned().unwrap_or_else(|| piece.to_string());
        }
        pack.patterns.iter().find_map(|(pieces, translated)| {
            capture(piece, pieces).filter(|args| args.iter().all(|a| a.trim_start().starts_with(|c: char| c.is_ascii_digit()))).map(|args| (translated.clone(), args.iter().map(|a| a.to_string()).collect::<Vec<_>>()))
        })
    };
    match found {
        Some((translated, args)) => fill(&translated, &args),
        None => piece.to_string(),
    }
}

/// If `text` fits the fixed `pieces` of a pattern, the parts in between.
fn capture<'a>(text: &'a str, pieces: &[String]) -> Option<Vec<&'a str>> {
    let (first, last) = (pieces.first()?, pieces.last()?);
    // A pattern needs some real words in it, or it would match anything.
    if pieces.iter().map(|p| p.chars().filter(|c| c.is_alphabetic()).count()).sum::<usize>() < 2 {
        return None;
    }
    if !text.starts_with(first.as_str()) || !text.ends_with(last.as_str()) || text.len() < first.len() + last.len() {
        return None;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    let mut args = Vec::new();
    for piece in &pieces[1..pieces.len() - 1] {
        let at = if piece.is_empty() { 0 } else { rest.find(piece.as_str())? };
        args.push(&rest[..at]);
        rest = &rest[at + piece.len()..];
    }
    args.push(rest);
    Some(args)
}

/// Put `args` into a translated pattern: `{}` takes them in order, `{0}`,
/// `{1}`… pick one by number (for languages that need a different order).
fn fill(pattern: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut next = 0;
    let mut chars = pattern.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '{' {
            if let Some(end) = pattern[i..].find('}') {
                let inside = &pattern[i + 1..i + end];
                let index = if inside.is_empty() {
                    next += 1;
                    Some(next - 1)
                } else {
                    inside.parse::<usize>().ok()
                };
                if let Some(arg) = index.and_then(|n| args.get(n)) {
                    out.push_str(arg);
                    while chars.peek().is_some_and(|(j, _)| *j <= i + end) {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_the_parts_between_fixed_text() {
        let pieces: Vec<String> = "Restored {} files ({}) to {}.".split("{}").map(str::to_string).collect();
        assert_eq!(capture("Restored 12 files (3.4 MB) to /Volumes/Drive.", &pieces), Some(vec!["12", "3.4 MB", "/Volumes/Drive"]));
        assert_eq!(capture("Something else entirely", &pieces), None);
        let bare: Vec<String> = "{}/{}".split("{}").map(str::to_string).collect();
        assert_eq!(capture("3/7", &bare), None);
    }

    #[test]
    fn peoples_own_names_are_not_patterns() {
        let of: Vec<String> = "{} of {}".split("{}").map(str::to_string).collect();
        let lord = capture("Lord of the Rings", &of).expect("fits the shape");
        assert!(!trusted(&of, &lord), "a folder name must not count as '{{}} of {{}}'");
        let sizes = capture("2.0 GB of 3.0 GB", &of).expect("fits the shape");
        assert!(trusted(&of, &sizes));
        let files: Vec<String> = "{} files".split("{}").map(str::to_string).collect();
        assert!(!trusted(&files, &capture("Tax files", &files).unwrap()));
        assert!(trusted(&files, &capture("508 files", &files).unwrap()));
    }

    #[test]
    fn fills_in_order_or_by_number() {
        let args = vec!["12".to_string(), "3 MB".to_string()];
        assert_eq!(fill("{} Dateien ({})", &args), "12 Dateien (3 MB)");
        assert_eq!(fill("({1}) {0} 個", &args), "(3 MB) 12 個");
        assert_eq!(fill("no holes {x}", &args), "no holes {x}");
    }

    /// Every pack is valid, and every translated pattern uses the same number
    /// of places as its English key (so nothing is dropped or repeated).
    #[test]
    fn packs_are_sound() {
        for (code, _, json) in LANGS.iter().filter(|(_, _, j)| !j.is_empty()) {
            let map: HashMap<String, String> = serde_json::from_str(json).unwrap_or_else(|e| panic!("{code}.json: {e}"));
            for (key, value) in &map {
                assert!(!value.trim().is_empty(), "{code}: empty translation for {key:?}");
                let wanted = key.matches("{}").count();
                let plain = value.matches("{}").count();
                let numbered: std::collections::BTreeSet<usize> = (0..wanted).filter(|n| value.contains(&format!("{{{n}}}"))).collect();
                assert!(plain == wanted || (plain == 0 && numbered.len() == wanted), "{code}: {key:?} has {wanted} places but its translation {value:?} does not");
            }
        }
    }
}
