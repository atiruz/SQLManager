//! Buscar y reemplazar sin distinguir mayúsculas. Las posiciones son en caracteres.

fn lower(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// Inicios de cada aparición, sin solaparse.
pub fn all(text: &str, needle: &str) -> Vec<usize> {
    let (text, needle) = (lower(text), lower(needle));
    let (mut out, mut i) = (Vec::new(), 0);
    while !needle.is_empty() && i + needle.len() <= text.len() {
        if text[i..i + needle.len()] == needle[..] {
            out.push(i);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Sustituye las apariciones que empiezan en `starts`.
pub fn replace(text: &str, starts: &[usize], length: usize, with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        if starts.contains(&i) {
            out.push_str(with);
            i += length;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_case_and_counts_characters() {
        let found = all("Año, año y AÑO", "año");
        assert_eq!(found, [0, 5, 11]);
        assert_eq!(replace("Año, año y AÑO", &found[1..], 3, "mes"), "Año, mes y mes");
        assert!(all("x", "").is_empty());
    }
}
