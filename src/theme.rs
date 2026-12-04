// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! Every color in the UI. `titanium` is the RAW Titanium palette
//! (brand/heptagram/palettes/raw-titanium.json); `terminal` uses the
//! terminal's own colors. The status colors (warn, bad) are functional and
//! sit outside the palette, which has no red or amber.

use ratatui::style::{Color, Modifier, Style};

pub const THEMES: &[&str] = &["titanium", "terminal"];

const VOID: Color = Color::Rgb(0x09, 0x0B, 0x10);
const GUNMETAL: Color = Color::Rgb(0x34, 0x3D, 0x4B);
const TITANIUM_WHITE: Color = Color::Rgb(0xF3, 0xF5, 0xF7);
const STEEL_BLUE: Color = Color::Rgb(0x84, 0x94, 0xA9);
const SILVER: Color = Color::Rgb(0xC7, 0xD0, 0xDD);

#[derive(Debug, Clone)]
pub struct Theme {
    pub base: Style,
    pub text: Style,
    pub dim: Style,
    pub border: Style,
    pub border_focus: Style,
    pub title: Style,
    pub value: Style,
    pub selected: Style,
    pub latency: Color,
    pub service: Color,
    pub good: Style,
    pub warn: Style,
    pub bad: Style,
    pub footer: Style,
    pub footer_key: Style,
}

impl Theme {
    pub fn named(name: &str) -> Self {
        match name {
            "terminal" => Self::terminal(),
            _ => Self::titanium(),
        }
    }

    fn titanium() -> Self {
        let warn = Color::Rgb(0xE5, 0xC0, 0x7B);
        let bad = Color::Rgb(0xE0, 0x6C, 0x75);
        Self {
            base: Style::default().bg(VOID).fg(SILVER),
            text: Style::default().fg(SILVER),
            dim: Style::default().fg(STEEL_BLUE),
            border: Style::default().fg(GUNMETAL),
            border_focus: Style::default().fg(STEEL_BLUE),
            title: Style::default()
                .fg(TITANIUM_WHITE)
                .add_modifier(Modifier::BOLD),
            value: Style::default()
                .fg(TITANIUM_WHITE)
                .add_modifier(Modifier::BOLD),
            selected: Style::default().bg(GUNMETAL).fg(TITANIUM_WHITE),
            latency: TITANIUM_WHITE,
            service: STEEL_BLUE,
            good: Style::default().fg(SILVER),
            warn: Style::default().fg(warn),
            bad: Style::default().fg(bad),
            footer: Style::default().bg(GUNMETAL).fg(SILVER),
            footer_key: Style::default()
                .bg(GUNMETAL)
                .fg(TITANIUM_WHITE)
                .add_modifier(Modifier::BOLD),
        }
    }

    fn terminal() -> Self {
        Self {
            base: Style::default(),
            text: Style::default(),
            dim: Style::default().fg(Color::DarkGray),
            border: Style::default().fg(Color::DarkGray),
            border_focus: Style::default().fg(Color::Cyan),
            title: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            value: Style::default().add_modifier(Modifier::BOLD),
            selected: Style::default().add_modifier(Modifier::REVERSED),
            latency: Color::Cyan,
            service: Color::DarkGray,
            good: Style::default().fg(Color::Green),
            warn: Style::default().fg(Color::Yellow),
            bad: Style::default().fg(Color::Red),
            footer: Style::default().add_modifier(Modifier::REVERSED),
            footer_key: Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        }
    }
}
