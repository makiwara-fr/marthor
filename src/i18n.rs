//! Internationalisation : textes d'interface chargés depuis `locales/<langue>.toml`,
//! langue et disposition clavier déduites de la locale de l'ordinateur.
//!
//! - Les fichiers `locales/*.toml` sont des tables TOML (aplaties en clés `a.b.c`).
//! - Langue choisie : `[general] language` de `config/video_audio.toml` (`"auto"` par défaut),
//!   sinon la locale système ; si elle n'est pas prise en charge, l'anglais (`en`) est utilisé.
//! - Une clé absente de la langue choisie retombe sur l'anglais, puis sur la clé elle-même.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

pub const LOCALES_DIR: &str = "locales";
pub const FALLBACK_LANGUAGE: &str = "en";

const EMBEDDED_LOCALES: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en.toml")),
    ("fr", include_str!("../locales/fr.toml")),
    ("de", include_str!("../locales/de.toml")),
    ("es", include_str!("../locales/es.toml")),
    ("pt", include_str!("../locales/pt.toml")),
    ("zh", include_str!("../locales/zh.toml")),
    ("ja", include_str!("../locales/ja.toml")),
];

/// Locale de l'ordinateur : langue ISO 639-1 en minuscules + région ISO 3166 en majuscules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemLocale {
    pub language: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Translations {
    pub language: String,
    strings: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

static TRANSLATIONS: OnceLock<Translations> = OnceLock::new();

/// Initialise les traductions globales (à appeler une fois au démarrage).
pub fn init(requested_language: &str) -> &'static Translations {
    TRANSLATIONS.get_or_init(|| Translations::load(requested_language))
}

pub fn translations() -> &'static Translations {
    TRANSLATIONS.get_or_init(|| Translations::load("auto"))
}

/// Traduit une clé.
pub fn t(key: &str) -> String {
    translations().get(key)
}

/// Traduit une clé et remplace les `{nom}` par les valeurs fournies.
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    translations().format(key, args)
}

/// Traduit `key` si elle existe, sinon renvoie `default` (textes issus de `maps/` et `weapons/`).
pub fn t_or(key: &str, default: &str) -> String {
    translations().lookup(key).unwrap_or_else(|| default.to_string())
}

/// Qualificatif d'arme venant d'un fichier TOML ("Forte", "Moyenne"…) → clé `rating.<minuscule>`.
pub fn rating(raw: &str) -> String {
    t_or(&format!("rating.{}", raw.to_lowercase()), raw)
}

impl Translations {
    pub fn load(requested: &str) -> Self {
        let available = available_languages();
        let requested = requested.trim().to_lowercase();
        let language = if requested.is_empty() || requested == "auto" {
            let locale = detect_system_locale();
            pick_language(&locale, &available)
        } else {
            let short = match requested.split(['-', '_']).next().unwrap_or("") {
                "cn" => "zh".to_string(),
                "jp" => "ja".to_string(),
                other => other.to_string(),
            };
            if available.contains(&short) {
                short
            } else {
                FALLBACK_LANGUAGE.to_string()
            }
        };
        Self {
            strings: load_language(&language),
            fallback: load_language(FALLBACK_LANGUAGE),
            language,
        }
    }

    pub fn lookup(&self, key: &str) -> Option<String> {
        self.strings.get(key).or_else(|| self.fallback.get(key)).cloned()
    }

    pub fn get(&self, key: &str) -> String {
        self.lookup(key).unwrap_or_else(|| key.to_string())
    }

    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut out = self.get(key);
        for (name, value) in args {
            out = out.replace(&format!("{{{name}}}"), value);
        }
        out
    }
}

/// Langues disponibles : fichiers de `locales/` + langues intégrées au binaire.
pub fn available_languages() -> Vec<String> {
    let mut langs: Vec<String> = EMBEDDED_LOCALES.iter().map(|(l, _)| l.to_string()).collect();
    if let Ok(entries) = fs::read_dir(LOCALES_DIR) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    let stem = stem.to_lowercase();
                    if !langs.contains(&stem) {
                        langs.push(stem);
                    }
                }
            }
        }
    }
    langs
}

/// Lit `locales/<lang>.toml` (prioritaire, modifiable) sinon la version intégrée.
fn load_language(language: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let embedded = EMBEDDED_LOCALES.iter().find(|(l, _)| *l == language).map(|(_, raw)| *raw);
    let path = Path::new(LOCALES_DIR).join(format!("{language}.toml"));
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => Some(raw),
        Err(_) => embedded.map(str::to_string),
    };
    let Some(raw) = raw else { return out };
    match raw.parse::<toml::Table>() {
        Ok(table) => flatten("", &toml::Value::Table(table), &mut out),
        Err(err) => {
            eprintln!("[i18n] {}: {err}", path.display());
            if let Some(embedded) = embedded {
                if let Ok(table) = embedded.parse::<toml::Table>() {
                    flatten("", &toml::Value::Table(table), &mut out);
                }
            }
        }
    }
    out
}

fn flatten(prefix: &str, value: &toml::Value, out: &mut HashMap<String, String>) {
    match value {
        toml::Value::Table(table) => {
            for (k, v) in table {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, v, out);
            }
        }
        toml::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

/// Première langue de la liste de préférences de l'utilisateur qui est prise en charge,
/// sinon l'anglais.
pub fn pick_language(locale: &SystemLocale, available: &[String]) -> String {
    match &locale.language {
        Some(lang) if available.contains(lang) => lang.clone(),
        _ => FALLBACK_LANGUAGE.to_string(),
    }
}

/// Parse `fr_FR.UTF-8@euro`, `en-US`, `de_CH`… en (langue, région).
pub fn parse_locale_tag(raw: &str) -> Option<(String, Option<String>)> {
    let tag = raw.trim().split(['.', '@']).next()?;
    if tag.is_empty() || tag.eq_ignore_ascii_case("c") || tag.eq_ignore_ascii_case("posix") {
        return None;
    }
    let mut parts = tag.split(['_', '-']);
    let lang = parts.next()?.to_lowercase();
    if lang.len() < 2 || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let region = parts
        .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|p| p.to_uppercase());
    Some((lang, region))
}

/// Détecte la locale de l'ordinateur (variables d'environnement, puis réglages macOS).
pub fn detect_system_locale() -> SystemLocale {
    let available = available_languages();
    let mut candidates: Vec<(String, Option<String>)> = Vec::new();

    #[allow(unused_mut)]
    let mut mac_region: Option<String> = None;
    #[cfg(target_os = "macos")]
    {
        // Langues préférées du système (ordre de préférence) + région des réglages.
        if let Some(out) = run_defaults("AppleLanguages") {
            for token in out.split('"').skip(1).step_by(2) {
                if let Some(parsed) = parse_locale_tag(token) {
                    candidates.push(parsed);
                }
            }
        }
        // Région choisie dans les réglages (`AppleLocale` = langue_RÉGION), utile pour le clavier.
        if let Some(out) = run_defaults("AppleLocale") {
            if let Some((lang, region)) = parse_locale_tag(out.trim()) {
                mac_region = region.clone();
                if candidates.is_empty() {
                    candidates.push((lang, region));
                }
            }
        }
    }

    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            for item in value.split(':') {
                if let Some(parsed) = parse_locale_tag(item) {
                    candidates.push(parsed);
                }
            }
        }
    }

    #[cfg(windows)]
    {
        if let Ok(value) = std::env::var("LANG") {
            if let Some(parsed) = parse_locale_tag(&value) {
                candidates.push(parsed);
            }
        }
    }

    // Région : celle du premier candidat qui en a une ; langue : première langue prise en charge.
    let region = mac_region.or_else(|| candidates.iter().find_map(|(_, r)| r.clone()));
    let language = candidates
        .iter()
        .map(|(l, _)| l)
        .find(|l| available.contains(l))
        .cloned()
        .or_else(|| candidates.first().map(|(l, _)| l.clone()));
    SystemLocale { language, region }
}

#[cfg(target_os = "macos")]
fn run_defaults(key: &str) -> Option<String> {
    let out = std::process::Command::new("defaults")
        .args(["read", "-g", key])
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Disposition de clavier la plus probable pour une locale : `"azerty"`, `"qwertz"` ou `"qwerty"`.
pub fn keyboard_layout_for(locale: &SystemLocale) -> &'static str {
    if let Some(region) = locale.region.as_deref() {
        return match region {
            "FR" | "BE" | "MC" => "azerty",
            "DE" | "AT" | "CH" | "LI" | "LU" | "CZ" | "SK" | "SI" | "HR" | "HU" | "RS" | "BA" => {
                "qwertz"
            }
            _ => "qwerty",
        };
    }
    match locale.language.as_deref() {
        Some("fr") => "azerty",
        Some("de" | "cs" | "sk" | "sl" | "hr" | "hu") => "qwertz",
        _ => "qwerty",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(l: &str, r: Option<&str>) -> SystemLocale {
        SystemLocale { language: Some(l.into()), region: r.map(Into::into) }
    }

    #[test]
    fn parses_locale_tags() {
        assert_eq!(parse_locale_tag("fr_FR.UTF-8"), Some(("fr".into(), Some("FR".into()))));
        assert_eq!(parse_locale_tag("en-US"), Some(("en".into(), Some("US".into()))));
        assert_eq!(parse_locale_tag("de"), Some(("de".into(), None)));
        assert_eq!(parse_locale_tag("C"), None);
        assert_eq!(parse_locale_tag("POSIX"), None);
    }

    #[test]
    fn unsupported_language_falls_back_to_english() {
        let available = vec!["en".to_string(), "fr".to_string()];
        assert_eq!(pick_language(&loc("fr", None), &available), "fr");
        assert_eq!(pick_language(&loc("ja", Some("JP")), &available), "en");
        assert_eq!(pick_language(&SystemLocale::default(), &available), "en");
    }

    #[test]
    fn layout_follows_region_then_language() {
        assert_eq!(keyboard_layout_for(&loc("fr", Some("FR"))), "azerty");
        assert_eq!(keyboard_layout_for(&loc("fr", Some("CH"))), "qwertz");
        assert_eq!(keyboard_layout_for(&loc("fr", Some("CA"))), "qwerty");
        assert_eq!(keyboard_layout_for(&loc("de", None)), "qwertz");
        assert_eq!(keyboard_layout_for(&loc("en", Some("US"))), "qwerty");
        assert_eq!(keyboard_layout_for(&SystemLocale::default()), "qwerty");
    }

    fn extract_placeholders(text: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            rest = &rest[start + 1..];
            if let Some(end) = rest.find('}') {
                out.push(&rest[..end]);
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    #[test]
    fn locale_files_share_the_same_keys() {
        let en = load_language("en");
        for &(lang, _) in EMBEDDED_LOCALES {
            if lang == "en" {
                continue;
            }
            let loc = load_language(lang);
            for (key, en_val) in &en {
                let loc_val = loc
                    .get(key)
                    .unwrap_or_else(|| panic!("clé manquante dans {lang}.toml : {key}"));
                assert_eq!(
                    extract_placeholders(loc_val),
                    extract_placeholders(en_val),
                    "placeholders divergents dans {lang}.toml pour la clé {key}"
                );
            }
            for key in loc.keys() {
                assert!(en.contains_key(key), "clé en trop dans {lang}.toml : {key}");
            }
        }
    }

    #[test]
    fn language_aliases_resolve_to_iso_codes() {
        assert_eq!(Translations::load("cn").language, "zh");
        assert_eq!(Translations::load("jp").language, "ja");
        assert_eq!(Translations::load("zh_CN").language, "zh");
        assert_eq!(Translations::load("ja-JP").language, "ja");
    }

    #[test]
    fn formats_placeholders() {
        let tr = Translations::load("en");
        assert_eq!(tr.format("pause.title", &[]), "PAUSE");
        assert_eq!(tr.get("clé.inexistante"), "clé.inexistante");
    }
}
