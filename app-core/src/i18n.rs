//! Idioma de la interfaz. Los textos se escriben en español y esa frase es la
//! clave de `i18n_en.tsv`; `{}` marca cada dato que se intercala.
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

static ENGLISH: AtomicBool = AtomicBool::new(false);

static TABLE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    include_str!("i18n_en.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(es, en)| (unescape(es), unescape(en)))
        .collect()
});

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                other => out.extend(other),
            },
            (c, false) => out.push(c),
        }
    }
    out
}

/// `choice` es la preferencia guardada (`es`, `en` o vacía para la del sistema)
/// y `system` el idioma del sistema, como `es-CL` o `en_US.UTF-8`.
pub fn choose(choice: &str, system: &str) -> &'static str {
    let wanted = if matches!(choice, "es" | "en") { choice } else { system };
    // Sin un idioma reconocible (`C`, vacío) queda el español de siempre.
    let wanted = wanted.to_lowercase();
    if wanted.starts_with("es") || matches!(wanted.as_str(), "" | "c" | "posix") {
        "es"
    } else {
        "en"
    }
}

/// Se fija al arrancar; un cambio de preferencia se ve al volver a abrir.
pub fn set_language(code: &str) {
    ENGLISH.store(code == "en", Ordering::Relaxed);
}

pub fn language() -> &'static str {
    if ENGLISH.load(Ordering::Relaxed) { "en" } else { "es" }
}

/// El idioma del sistema operativo.
pub fn system_language() -> String {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // El idioma primario del español es 0x0A.
        let id = unsafe { GetUserDefaultUILanguage() };
        if id & 0x3ff == 0x0a { "es".into() } else { "en".into() }
    }
    #[cfg(not(windows))]
    {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default()
    }
}

/// El texto en el idioma elegido; sin traducción, queda en español.
pub fn tr(spanish: &'static str) -> &'static str {
    lookup(spanish).unwrap_or(spanish)
}

/// La traducción, si se está en otro idioma y la hay.
pub fn lookup(spanish: &str) -> Option<&'static str> {
    if !ENGLISH.load(Ordering::Relaxed) {
        return None;
    }
    TABLE.get(spanish).map(String::as_str)
}

/// Pone cada dato en el siguiente `{}` de la plantilla.
pub fn fill(template: &str, values: &[&dyn Display]) -> String {
    let mut parts = template.split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    let mut values = values.iter();
    for part in parts {
        if let Some(value) = values.next() {
            out += &value.to_string();
        }
        out += part;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_system_unless_a_language_was_chosen() {
        assert_eq!(choose("", "es_CL.UTF-8"), "es");
        assert_eq!(choose("", "en-US"), "en");
        assert_eq!(choose("", "pt_BR.UTF-8"), "en");
        assert_eq!(choose("", ""), "es");
        assert_eq!(choose("es", "en-US"), "es");
        assert_eq!(choose("en", "es-CL"), "en");
    }

    #[test]
    fn every_translation_keeps_its_placeholders() {
        assert!(TABLE.len() > 900);
        for (es, en) in TABLE.iter() {
            assert_eq!(es.matches("{}").count(), en.matches("{}").count(), "{es}");
        }
        assert_eq!(fill("Filas: {} de {}", &[&1, &"dos"]), "Filas: 1 de dos");
    }
}
