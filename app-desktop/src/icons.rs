//! Iconos propios en SVG, teñidos con el color que toque.
use iced::widget::svg::{self, Svg};
use iced::{color, Color, Theme};

pub const BLUE: Color = color!(0x5b9bf0);
pub const TEAL: Color = color!(0x35c0b5);
pub const GREEN: Color = color!(0x52c479);
pub const ORANGE: Color = color!(0xf2a33c);
pub const PURPLE: Color = color!(0xb184e8);
pub const YELLOW: Color = color!(0xe3c14f);
pub const RED: Color = color!(0xe0575b);
pub const GRAY: Color = color!(0x8a9bb0);
pub const WHITE: Color = color!(0xe6edf5);

macro_rules! icon {
    ($($name:ident: $body:literal),* $(,)?) => {
        $(pub const $name: &str = concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"##,
            $body, "</svg>");)*
    };
}

icon! {
    PLUS: r#"<path d="M8 3v10M3 8h10"/>"#,
    MINUS: r#"<path d="M3 8h10"/>"#,
    PENCIL: r#"<path d="M3 13l1-3 7-7 2 2-7 7z"/>"#,
    TRASH: r#"<path d="M3 4h10M6 4V2.5h4V4M4.5 4l.7 9.5h5.6l.7-9.5"/>"#,
    PLAY: r##"<path d="M5 3l8 5-8 5z" fill="#000"/>"##,
    STOP: r##"<path d="M4 4h8v8H4z" fill="#000"/>"##,
    CHECK: r#"<path d="M3 8.5l3.5 3.5L13 4.5"/>"#,
    CROSS: r#"<path d="M4 4l8 8M12 4l-8 8"/>"#,
    UNDO: r#"<path d="M6 3L3 6l3 3M3 6h6a4 4 0 010 8H7"/>"#,
    BOLT: r#"<path d="M9 1.5L3.5 9H8l-1 5.5L12.5 7H8z"/>"#,
    CLOCK: r#"<circle cx="8" cy="8" r="6"/><path d="M8 4.5V8l2.5 1.5"/>"#,
    UPLOAD: r#"<path d="M8 10V2.5M5 5l3-2.5L11 5M3 10.5V13h10v-2.5"/>"#,
    SERVER: r#"<path d="M2.5 3h11v4h-11zM2.5 9h11v4h-11zM5 5h.1M5 11h.1"/>"#,
    DATABASE: r#"<ellipse cx="8" cy="3.8" rx="5" ry="2"/><path d="M3 3.8v8.4c0 1.100 2.2 2 5 2s5-.9 5-2V3.8M3 8c0 1.1 2.2 2 5 2s5-.9 5-2"/>"#,
    FOLDER: r##"<path d="M2 4h4l1.5 1.8H14V13H2z" fill="#000"/>"##,
    TABLE: r#"<path d="M2.5 3h11v10h-11zM2.5 6.5h11M6.5 6.5V13"/>"#,
    EYE: r#"<path d="M1.5 8s2.4-4.2 6.5-4.2S14.5 8 14.5 8s-2.4 4.2-6.5 4.2S1.5 8 1.5 8z"/><circle cx="8" cy="8" r="1.8"/>"#,
    SEQUENCE: r#"<path d="M6 2.5L5 13.5M11 2.5l-1 11M3 6h11M2 10.5h11"/>"#,
    FUNCTION: r#"<path d="M11.5 2.8C9 2 8.2 3.6 7.8 6L6.8 11c-.4 2.2-1.4 3.2-3.3 2.4M5 7h6"/>"#,
    SET: r#"<path d="M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3"/>"#,
    PROCEDURE: r#"<path d="M2.5 2.5h11v11h-11zM6 11V5h2.5a2 2 0 010 4H6"/>"#,
    TYPE: r#"<path d="M3 4V3h10v1M8 3v10M6 13h4"/>"#,
    INDEX: r#"<path d="M6 4h8M6 8h8M6 12h8M2.5 4h.1M2.5 8h.1M2.5 12h.1"/>"#,
    QUERY: r#"<path d="M3 4l4 4-4 4M8.5 12.5H13"/>"#,
    RIGHT: r#"<path d="M6 4l4 4-4 4"/>"#,
    DOWN: r#"<path d="M4 6l4 4 4-4"/>"#,
}

pub fn icon<'a>(source: &'static str, tint: Color) -> Svg<'a, Theme> {
    Svg::new(svg::Handle::from_memory(source.as_bytes()))
        .width(14)
        .height(14)
        .style(move |_, _| svg::Style { color: Some(tint) })
}
