// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! Drawing. Reads `App` and the run's `Live` snapshot; never changes state.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Block, BorderType, Cell, Chart, Clear, Dataset, GraphType, LineGauge, Paragraph, Row,
    Sparkline, Table, Wrap,
};

use crate::app::{App, FIELDS, SETTINGS, Screen};
use crate::engine::{Live, Plan, Point};
use crate::theme::Theme;

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    f.render_widget(Block::default().style(app.theme.base), area);
    match app.screen {
        Screen::Welcome => welcome(f, app, area),
        Screen::Setup => setup(f, app, area),
        Screen::Run => run(f, app, area),
        Screen::Settings => {
            match app.back {
                Screen::Run => run(f, app, area),
                _ => setup(f, app, area),
            }
            settings(f, app, area);
        }
    }
}

// ── formatting ───────────────────────────────────────────────────────────

pub fn fmt_us(us: u64) -> String {
    match us {
        0..=999 => format!("{us}µs"),
        1_000..=99_999 => format!("{:.2}ms", us as f64 / 1e3),
        100_000..=999_999 => format!("{:.0}ms", us as f64 / 1e3),
        _ => format!("{:.2}s", us as f64 / 1e6),
    }
}

pub fn fmt_count(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn panel<'a>(t: &Theme, title: &'a str) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(t.border)
        .title(Span::styled(format!(" {title} "), t.dim))
}

fn footer(f: &mut Frame, app: &App, area: Rect, keys: &[(&str, &str)]) {
    let t = &app.theme;
    let mut spans = vec![Span::styled(" ", t.footer)];
    for (k, label) in keys {
        spans.push(Span::styled(format!(" {k} "), t.footer_key));
        spans.push(Span::styled(format!("{label}  "), t.footer));
    }
    if let Some(note) = &app.note {
        spans.push(Span::styled(format!("│ {note}"), t.footer));
    }
    f.render_widget(Paragraph::new(Line::from(spans)).style(t.footer), area);
}

// ── welcome ──────────────────────────────────────────────────────────────

const WORDMARK: [&str; 5] = [
    "█████ █   █ ████   ████ █████",
    "█     █   █ █   █ █     █    ",
    "█████ █   █ ████  █  ██ ████ ",
    "    █ █   █ █  █  █   █ █    ",
    "█████ █████ █   █  ████ █████",
];

fn welcome(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let box_ = centered(body, 86, 24);
    let mut lines: Vec<Line> = vec![Line::default()];
    lines.extend(WORDMARK.iter().map(|l| Line::styled(*l, t.title)));
    lines.push(Line::default());
    lines.push(Line::styled(
        "an HTTP load tester that measures latency honestly",
        t.dim,
    ));
    lines.push(Line::default());
    for text in [
        "Surge sends requests on a fixed schedule. Each request's latency is timed from",
        "when it was due to go out, not from when it was finally sent, so a server that",
        "stalls can't hide the requests that piled up behind the stall.",
        "",
        "Most load testers wait for a reply before they send again. When the server",
        "freezes, they quietly stop sending, and the freeze barely shows in their p99.",
        "That error is called coordinated omission. Surge shows both lines: latency",
        "(from the due time) and service time (from the send), so you can see the gap.",
        "",
        "No server to try it on? In another terminal: surge serve --stall-every 10s",
    ] {
        lines.push(Line::styled(text, t.text));
    }
    let p = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .block(panel(t, "welcome"));
    f.render_widget(Clear, box_);
    f.render_widget(p.style(t.base), box_);
    footer(
        f,
        app,
        foot,
        &[("Enter", "continue"), ("F2", "settings"), ("q", "quit")],
    );
}

// ── setup ────────────────────────────────────────────────────────────────

fn setup(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let box_ = centered(body, 72, 16);
    let block = panel(t, "new run").border_style(t.border_focus);
    let inner = block.inner(box_);
    f.render_widget(block, box_);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("surge ", t.title),
            Span::styled(format!("{} ", app.form.values[0]), t.dim),
        ]),
        Line::default(),
    ];
    for (i, label) in FIELDS.iter().enumerate() {
        let focused = i == app.form.cursor;
        let value = &app.form.values[i];
        let cursor = if focused { "▏" } else { "" };
        lines.push(Line::from(vec![
            Span::styled(if focused { "› " } else { "  " }, t.title),
            Span::styled(format!("{label:<24}"), if focused { t.text } else { t.dim }),
            Span::styled(
                value.clone(),
                match (focused, app.form.fresh) {
                    (true, true) => t.selected,
                    (true, false) => t.value,
                    _ => t.text,
                },
            ),
            Span::styled(cursor, t.value),
        ]));
    }
    lines.push(Line::default());
    match &app.form.error {
        Some(e) => lines.push(Line::styled(format!("  {e}"), t.bad)),
        None => lines.push(Line::styled(
            "  Type to replace the highlighted value. Durations take ms, s, m or h.",
            t.dim,
        )),
    }
    lines.push(Line::styled(
        "  No server handy? Run: surge serve --stall-every 10s",
        t.dim,
    ));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    footer(
        f,
        app,
        foot,
        &[
            ("Enter", "start"),
            ("Tab", "next field"),
            ("←→", "step value"),
            ("Del", "clear"),
            ("F2", "settings"),
            ("F1", "about"),
            ("Esc", "quit"),
        ],
    );
}

// ── settings ─────────────────────────────────────────────────────────────

fn settings(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let s = &app.settings;
    let box_ = centered(area, 56, SETTINGS.len() as u16 + 6);
    f.render_widget(Clear, box_);
    let block = panel(t, "settings")
        .border_style(t.border_focus)
        .style(t.base);
    let inner = block.inner(box_);
    f.render_widget(block, box_);
    let rate = if s.rate == 0 {
        "max".into()
    } else {
        format!("{}/s", s.rate)
    };
    let values = [
        s.theme.clone(),
        rate,
        s.connections.to_string(),
        format!("{}s", s.duration_secs),
        fmt_us(s.timeout_ms * 1_000),
        if s.show_service {
            "on".into()
        } else {
            "off".into()
        },
        format!("{} fps", s.refresh_hz),
    ];
    let mut lines = vec![Line::default()];
    for (i, (label, value)) in SETTINGS.iter().zip(values).enumerate() {
        let sel = i == app.settings_cursor;
        let style = if sel { t.selected } else { t.text };
        let value = if sel {
            format!("‹ {value} ›")
        } else {
            format!("  {value}  ")
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {label:<22}"), style),
            Span::styled(format!("{value:>24}  "), style),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        "  ↑↓ choose   ←→ change   Esc save and close",
        t.dim,
    ));
    f.render_widget(Paragraph::new(lines), inner);
}

// ── run ──────────────────────────────────────────────────────────────────

fn run(f: &mut Frame, app: &App, area: Rect) {
    let Some(r) = &app.run else {
        return setup(f, app, area);
    };
    let live = r.live.lock().unwrap();
    let finished = r.is_finished();
    let [header, tiles, chart, bottom, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(4),
        Constraint::Min(8),
        Constraint::Length(10),
        Constraint::Length(1),
    ])
    .areas(area);

    run_header(f, app, &r.plan, &live, finished, header);
    run_tiles(f, app, &r.plan, &live, tiles);
    run_chart(f, app, &r.plan, &live, chart);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(bottom);
    run_percentiles(f, app, &live, left);
    run_status(f, app, &r.plan, &live, right);

    if finished {
        footer(
            f,
            app,
            foot,
            &[
                ("r", "rerun"),
                ("n", "new run"),
                ("e", "export JSON"),
                ("t", "service time"),
                ("s", "settings"),
                ("q", "quit"),
            ],
        );
    } else {
        footer(
            f,
            app,
            foot,
            &[
                ("Esc", "stop"),
                ("t", "service time"),
                ("e", "export JSON"),
                ("q", "quit"),
            ],
        );
    }
}

fn run_header(f: &mut Frame, app: &App, plan: &Plan, live: &Live, finished: bool, area: Rect) {
    let t = &app.theme;
    let block = Block::bordered()
        .border_style(t.border)
        .title(Span::styled(" surge ", t.title));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [left, right] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(36)]).areas(inner);
    let rate = if plan.rate == 0 {
        "max rate".into()
    } else {
        format!("{}/s", fmt_count(plan.rate))
    };
    let mut spans = vec![
        Span::styled(format!(" {} ", plan.method), t.value),
        Span::styled(plan.url.clone(), t.text),
        Span::styled(format!("   {rate} · {} conns", plan.connections), t.dim),
    ];
    if let Some(fatal) = &live.fatal {
        spans.push(Span::styled(format!("   {fatal}"), t.bad));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), left);

    let total = plan.duration.as_secs_f64();
    let elapsed = live.elapsed.as_secs_f64();
    let label = if finished {
        format!("done {elapsed:.1}s")
    } else {
        format!("{elapsed:.0}s / {total:.0}s")
    };
    let gauge = LineGauge::default()
        .ratio((elapsed / total).clamp(0.0, 1.0))
        .label(Span::styled(format!("{label:>11} "), t.text))
        .filled_style(Style::default().fg(app.theme.latency))
        .unfilled_style(t.border);
    f.render_widget(gauge, right);
}

fn run_tiles(f: &mut Frame, app: &App, plan: &Plan, live: &Live, area: Rect) {
    let t = &app.theme;
    let errors_style = if live.errors > 0 {
        t.bad.add_modifier(Modifier::BOLD)
    } else {
        t.value
    };
    let svc = |q: f64| format!("svc {}", fmt_us(live.service.quantile(q)));
    let tiles: [(&str, String, Style, String); 6] = [
        (
            "requests",
            fmt_count(live.requests()),
            t.value,
            format!("{} ok", fmt_count(live.ok)),
        ),
        (
            "rate",
            format!("{}/s", fmt_count(live.achieved_rate(plan.duration) as u64)),
            t.value,
            "achieved".into(),
        ),
        (
            "errors",
            fmt_count(live.errors),
            errors_style,
            live.error_kinds
                .keys()
                .copied()
                .collect::<Vec<_>>()
                .join(" "),
        ),
        ("p50", fmt_us(live.latency.quantile(0.5)), t.value, svc(0.5)),
        (
            "p99",
            fmt_us(live.latency.quantile(0.99)),
            t.value,
            svc(0.99),
        ),
        (
            "max",
            fmt_us(live.latency.max()),
            t.value,
            format!("svc {}", fmt_us(live.service.max())),
        ),
    ];
    let areas = Layout::horizontal([Constraint::Ratio(1, 6); 6]).split(area);
    for ((title, value, style, sub), a) in tiles.into_iter().zip(areas.iter()) {
        let mut lines = vec![Line::styled(format!(" {value}"), style)];
        if app.settings.show_service || !sub.starts_with("svc") {
            lines.push(Line::styled(format!(" {sub}"), t.dim));
        }
        f.render_widget(Paragraph::new(lines).block(panel(t, title)), *a);
    }
}

fn run_chart(f: &mut Frame, app: &App, plan: &Plan, live: &Live, area: Rect) {
    let t = &app.theme;
    let ms = |us: u64| us as f64 / 1e3;
    let lat: Vec<(f64, f64)> = live
        .timeline
        .iter()
        .map(|p| (p.second as f64 + 1.0, ms(p.p99_us)))
        .collect();
    let svc: Vec<(f64, f64)> = live
        .timeline
        .iter()
        .map(|p| (p.second as f64 + 1.0, ms(p.service_p99_us)))
        .collect();
    let x_max = plan
        .duration
        .as_secs_f64()
        .max(live.timeline.len() as f64)
        .max(1.0);
    let peak = lat
        .iter()
        .chain(svc.iter())
        .map(|p| p.1)
        .fold(0.0, f64::max);
    let y_max = if peak > 0.0 { peak * 1.15 } else { 1.0 };

    let mut sets = vec![
        Dataset::default()
            .name("latency p99")
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(t.latency))
            .data(&lat),
    ];
    if app.settings.show_service {
        sets.push(
            Dataset::default()
                .name("service p99")
                .marker(Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::default().fg(t.service))
                .data(&svc),
        );
    }
    let y_label = |v: f64| Span::styled(fmt_us((v * 1e3) as u64), t.dim);
    let chart = Chart::new(sets)
        .block(panel(t, "p99 latency per second"))
        .x_axis(
            Axis::default()
                .bounds([0.0, x_max])
                .style(t.border)
                .labels(vec![
                    Span::styled("0s", t.dim),
                    Span::styled(format!("{:.0}s", x_max / 2.0), t.dim),
                    Span::styled(format!("{x_max:.0}s"), t.dim),
                ]),
        )
        .y_axis(
            Axis::default()
                .bounds([0.0, y_max])
                .style(t.border)
                .labels(vec![y_label(0.0), y_label(y_max / 2.0), y_label(y_max)]),
        )
        .legend_position(Some(ratatui::widgets::LegendPosition::TopLeft));
    f.render_widget(chart, area);
}

fn run_percentiles(f: &mut Frame, app: &App, live: &Live, area: Rect) {
    let t = &app.theme;
    let rows = [
        ("p50", 0.5),
        ("p90", 0.9),
        ("p99", 0.99),
        ("p99.9", 0.999),
        ("p99.99", 0.9999),
    ]
    .into_iter()
    .map(|(name, q)| (name, live.latency.quantile(q), live.service.quantile(q)))
    .chain([("max", live.latency.max(), live.service.max())])
    .map(|(name, a, b)| {
        let gap = if b > 0 && a > b.saturating_mul(2) {
            format!("×{:.0}", a as f64 / b as f64)
        } else {
            String::new()
        };
        Row::new(vec![
            Cell::from(Span::styled(format!(" {name}"), t.dim)),
            Cell::from(Span::styled(fmt_us(a), t.value)),
            Cell::from(Span::styled(
                if app.settings.show_service {
                    fmt_us(b)
                } else {
                    String::new()
                },
                t.text,
            )),
            Cell::from(Span::styled(
                if app.settings.show_service {
                    gap
                } else {
                    String::new()
                },
                t.warn,
            )),
        ])
    });
    let header = Row::new(vec![
        Cell::from(""),
        Cell::from(Span::styled("latency", t.dim)),
        Cell::from(Span::styled(
            if app.settings.show_service {
                "service"
            } else {
                ""
            },
            t.dim,
        )),
        Cell::from(Span::styled(
            if app.settings.show_service {
                "hidden"
            } else {
                ""
            },
            t.dim,
        )),
    ]);
    let table = Table::new(
        rows,
        [
            Constraint::Length(9),
            Constraint::Length(11),
            Constraint::Length(11),
            Constraint::Min(6),
        ],
    )
    .header(header)
    .block(panel(t, "percentiles"));
    f.render_widget(table, area);
}

fn run_status(f: &mut Frame, app: &App, plan: &Plan, live: &Live, area: Rect) {
    let t = &app.theme;
    let [codes, spark] =
        Layout::horizontal([Constraint::Length(26), Constraint::Min(0)]).areas(area);
    let mut lines: Vec<Line> = live
        .status
        .iter()
        .map(|(code, n)| {
            let style = match code {
                200..=399 => t.good,
                400..=499 => t.warn,
                _ => t.bad,
            };
            Line::from(vec![
                Span::styled(format!(" {code}"), style),
                Span::styled(format!("  {:>10}", fmt_count(*n)), t.text),
            ])
        })
        .collect();
    for (kind, n) in &live.error_kinds {
        lines.push(Line::from(vec![
            Span::styled(format!(" {kind:<7}"), t.bad),
            Span::styled(format!("{:>8}", fmt_count(*n)), t.text),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::styled(" waiting…", t.dim));
    }
    f.render_widget(Paragraph::new(lines).block(panel(t, "responses")), codes);

    let data = spark_columns(&live.timeline, plan, spark.width.saturating_sub(2) as usize);
    let peak = live.timeline.iter().map(|p| p.requests).max().unwrap_or(0);
    let title = format!("throughput, peak {}/s", fmt_count(peak));
    f.render_widget(
        Sparkline::default()
            .block(panel(t, &title))
            .data(data)
            .style(Style::default().fg(t.service)),
        spark,
    );
}

/// Requests per second resampled to `width` columns over the same time span
/// as the latency chart (the planned duration, or longer if the run ran
/// over), so bars line up with the chart and fill the panel when the run
/// ends. A column spanning several seconds shows the busiest one.
fn spark_columns(timeline: &[Point], plan: &Plan, width: usize) -> Vec<u64> {
    let n = timeline.len();
    let total = (plan.duration.as_secs_f64().ceil() as usize).max(n).max(1);
    (0..width)
        .map_while(|c| {
            let lo = c * total / width;
            let hi = ((c + 1) * total / width).max(lo + 1).min(n);
            (lo < n).then(|| {
                timeline[lo..hi]
                    .iter()
                    .map(|p| p.requests)
                    .max()
                    .unwrap_or(0)
            })
        })
        .collect()
}
