//! Colores del SQL en el editor de Iced, a partir de las reglas del núcleo.
use app_core::engine::{self, SqlColor};
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::{color, Color, Font};
use std::ops::Range;
use std::sync::Arc;

/// Trozos coloreados de cada línea, en bytes.
pub type Lines = Arc<Vec<Vec<(Range<usize>, SqlColor)>>>;

pub fn lines(text: &str) -> Lines {
    let spans = engine::highlight_sql(text.to_string());
    // Byte en que empieza cada unidad UTF-16.
    let mut at = Vec::with_capacity(text.len() + 1);
    for (byte, c) in text.char_indices() {
        at.extend(std::iter::repeat_n(byte, c.len_utf16()));
    }
    at.push(text.len());
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        let found = spans.iter().filter_map(|s| {
            let from = at[s.start as usize].max(start);
            let to = at[(s.start + s.length) as usize].min(end);
            (from < to).then(|| (from - start..to - start, s.color))
        });
        out.push(found.collect());
        start = end + 1;
    }
    Arc::new(out)
}

pub struct Sql {
    lines: Lines,
    current: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings(pub Lines);

impl Highlighter for Sql {
    type Settings = Settings;
    type Highlight = SqlColor;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, SqlColor)>;

    fn new(settings: &Settings) -> Self {
        Self { lines: settings.0.clone(), current: 0 }
    }

    fn update(&mut self, settings: &Settings) {
        self.lines = settings.0.clone();
        self.current = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.current = self.current.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let mut found = self.lines.get(self.current).cloned().unwrap_or_default();
        self.current += 1;
        // Nunca se colorea fuera de la línea que se está dibujando.
        found.retain(|(r, _)| line.get(r.clone()).is_some());
        found.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

pub fn color_of(kind: SqlColor) -> Color {
    match kind {
        SqlColor::Plain => color!(0xe6edf5),
        SqlColor::Keyword => color!(0x6eaaff),
        SqlColor::Type => color!(0x78c8eb),
        SqlColor::Function => color!(0xe6d778),
        SqlColor::Operator => color!(0xf082aa),
        SqlColor::Str => color!(0xe6aa64),
        SqlColor::Number => color!(0x8cd28c),
        SqlColor::Comment => color!(0x808a96),
    }
}

pub fn format(kind: &SqlColor, _: &iced::Theme) -> highlighter::Format<Font> {
    highlighter::Format { color: Some(color_of(*kind)), font: None }
}
