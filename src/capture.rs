// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! Renders the app into an in-memory terminal and writes it as HTML, so the
//! README screenshot is the real UI after a real run (`--capture`), turned
//! into a PNG by `tools/capture.mjs`.

use std::fmt::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};

use crate::app::App;
use crate::ui;

fn hex(c: Color, fallback: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Reset => fallback.to_string(),
        Color::Black => "#000000".into(),
        Color::Red => "#e06c75".into(),
        Color::Green => "#98c379".into(),
        Color::Yellow => "#e5c07b".into(),
        Color::Blue => "#61afef".into(),
        Color::Magenta => "#c678dd".into(),
        Color::Cyan => "#56b6c2".into(),
        Color::Gray => "#abb2bf".into(),
        Color::DarkGray => "#5c6370".into(),
        Color::White => "#ffffff".into(),
        _ => fallback.to_string(),
    }
}

pub fn to_html(app: &App, width: u16, height: u16) -> anyhow::Result<String> {
    let mut term = Terminal::new(TestBackend::new(width, height))?;
    term.draw(|f| ui::draw(f, app))?;
    let buf = term.backend().buffer();

    let mut out = String::from(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>\
         body{margin:0;background:#090b10}\
         pre{margin:0;padding:18px 22px;font:15px/1.15 'Cascadia Mono','DejaVu Sans Mono',Consolas,monospace;color:#c7d0dd}\
         span{white-space:pre}</style></head><body><pre>",
    );
    for y in 0..height {
        let mut run_style: Option<(String, String, bool)> = None;
        let mut text = String::new();
        let flush =
            |out: &mut String, style: &Option<(String, String, bool)>, text: &mut String| {
                if let Some((fg, bg, bold)) = style {
                    let weight = if *bold { "font-weight:bold;" } else { "" };
                    let _ = write!(
                        out,
                        "<span style=\"color:{fg};background:{bg};{weight}\">{text}</span>"
                    );
                }
                text.clear();
            };
        for x in 0..width {
            let cell = &buf[(x, y)];
            let mut fg = hex(cell.fg, "#c7d0dd");
            let mut bg = hex(cell.bg, "#090b10");
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let style = Some((fg, bg, cell.modifier.contains(Modifier::BOLD)));
            if style != run_style {
                flush(&mut out, &run_style, &mut text);
                run_style = style;
            }
            for ch in cell.symbol().chars() {
                match ch {
                    '<' => text.push_str("&lt;"),
                    '>' => text.push_str("&gt;"),
                    '&' => text.push_str("&amp;"),
                    c => text.push(c),
                }
            }
        }
        flush(&mut out, &run_style, &mut text);
        out.push('\n');
    }
    out.push_str("</pre></body></html>\n");
    Ok(out)
}
