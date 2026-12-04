// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! TUI state and key handling. Drawing lives in `ui.rs` and reads this state
//! without changing it, so the same `App` renders to a terminal or, for
//! README captures, to an in-memory buffer.

use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::runtime::Handle;

use crate::engine::{self, Plan, Run, Summary};
use crate::settings::Settings;
use crate::theme::{THEMES, Theme};
use crate::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    Setup,
    Run,
    Settings,
}

pub const FIELDS: [&str; 4] = ["URL", "Rate (req/s, 0 = max)", "Connections", "Duration"];

#[derive(Debug, Default)]
pub struct Form {
    pub values: [String; 4],
    pub cursor: usize,
    pub error: Option<String>,
    /// The focused field hasn't been typed in since it got focus, so the
    /// first character replaces its value instead of appending to it.
    pub fresh: bool,
}

const RATES: [u64; 10] = [
    0, 100, 500, 1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000,
];
const CONNECTIONS: [usize; 9] = [1, 10, 25, 50, 64, 100, 200, 500, 1_000];
const DURATIONS: [u64; 8] = [5, 10, 15, 30, 60, 120, 300, 600];

/// The next value in `list` above (or below) `cur`, stopping at the ends.
fn step<T: Copy + PartialOrd>(list: &[T], cur: T, up: bool) -> T {
    if up {
        list.iter()
            .copied()
            .find(|&v| v > cur)
            .unwrap_or(list[list.len() - 1])
    } else {
        list.iter()
            .rev()
            .copied()
            .find(|&v| v < cur)
            .unwrap_or(list[0])
    }
}

/// The rows of the settings screen, in order.
pub const SETTINGS: [&str; 7] = [
    "Theme",
    "Default rate",
    "Default connections",
    "Default duration",
    "Request timeout",
    "Show service time",
    "Refresh rate",
];

pub struct App {
    pub settings: Settings,
    pub theme: Theme,
    pub screen: Screen,
    /// Where Welcome and Settings return to.
    pub back: Screen,
    pub form: Form,
    pub run: Option<Run>,
    pub settings_cursor: usize,
    /// One-line message for the footer (export path, save error, warnings).
    pub note: Option<String>,
    pub quit: bool,
    /// The settings defaults overlaid with the command line (method, headers,
    /// body, and any rate, connections or duration given). The form edits a
    /// copy, so command-line values are never saved as defaults.
    template: Plan,
    pending: Option<Plan>,
    rt: Handle,
}

impl App {
    pub fn new(rt: Handle, settings: Settings, template: Plan, start_now: bool) -> Self {
        let theme = Theme::named(&settings.theme);
        let url = if template.url.is_empty() {
            settings.last_url.clone()
        } else {
            template.url.clone()
        };
        let form = Form {
            values: [
                url,
                template.rate.to_string(),
                template.connections.to_string(),
                format!("{}s", template.duration.as_secs_f64()),
            ],
            fresh: true,
            ..Form::default()
        };
        let next = if start_now {
            Screen::Run
        } else {
            Screen::Setup
        };
        let mut app = Self {
            screen: if settings.welcome_seen {
                next
            } else {
                Screen::Welcome
            },
            back: next,
            settings,
            theme,
            form,
            run: None,
            settings_cursor: 0,
            note: None,
            quit: false,
            pending: start_now.then(|| template.clone()),
            template,
            rt,
        };
        if app.screen == Screen::Run {
            app.start_pending();
        }
        app
    }

    /// Shows a finished run without a terminal (for README captures).
    pub fn with_run(rt: Handle, settings: Settings, run: Run) -> Self {
        let mut app = Self::new(
            rt,
            Settings {
                welcome_seen: true,
                ..settings
            },
            run.plan.clone(),
            false,
        );
        app.screen = Screen::Run;
        app.run = Some(run);
        app
    }

    fn start_pending(&mut self) {
        if let Some(plan) = self.pending.take() {
            match engine::start(&self.rt, plan) {
                Ok(run) => {
                    self.run = Some(run);
                    self.screen = Screen::Run;
                }
                Err(e) => {
                    self.form.error = Some(format!("{e:#}"));
                    self.screen = Screen::Setup;
                }
            }
        }
    }

    fn plan_from_form(&self) -> Result<Plan, String> {
        let v = &self.form.values;
        let mut plan = self.template.clone();
        plan.url = v[0].trim().to_string();
        plan.rate = v[1]
            .trim()
            .parse()
            .map_err(|_| "rate must be a whole number".to_string())?;
        plan.connections = v[2]
            .trim()
            .parse()
            .ok()
            .filter(|&c| c > 0)
            .ok_or("connections must be at least 1")?;
        plan.duration = engine::parse_duration(&v[3])?;
        plan.timeout = Duration::from_millis(self.settings.timeout_ms);
        Ok(plan)
    }

    fn open(&mut self, screen: Screen) {
        if self.screen == Screen::Welcome {
            // Leaving the welcome any way at all counts as having seen it.
            self.mark_welcome_seen();
        } else if self.screen != Screen::Settings {
            self.back = self.screen;
        }
        self.screen = screen;
    }

    fn mark_welcome_seen(&mut self) {
        if !self.settings.welcome_seen {
            self.settings.welcome_seen = true;
            self.save_settings();
        }
    }

    /// Returns from Welcome or Settings. A run queued from the command line
    /// starts here; with nothing to show on the run screen, go to the form.
    fn go_back(&mut self) {
        self.screen = self.back;
        if self.screen == Screen::Run && self.run.is_none() {
            if self.pending.is_some() {
                self.start_pending();
            } else {
                self.screen = Screen::Setup;
            }
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.note = Some(format!("could not save settings: {e}"));
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit();
            return;
        }
        match key.code {
            KeyCode::F(1) if self.screen != Screen::Welcome => return self.open(Screen::Welcome),
            KeyCode::F(2) if self.screen != Screen::Settings => return self.open(Screen::Settings),
            _ => {}
        }
        match self.screen {
            Screen::Welcome => self.welcome_key(key),
            Screen::Setup => self.setup_key(key),
            Screen::Run => self.run_key(key),
            Screen::Settings => self.settings_key(key),
        }
    }

    fn quit(&mut self) {
        if let Some(run) = &self.run {
            run.stop();
        }
        self.quit = true;
    }

    fn welcome_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit(),
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Esc => {
                self.mark_welcome_seen();
                self.go_back();
            }
            _ => {}
        }
    }

    fn setup_key(&mut self, key: KeyEvent) {
        let f = &mut self.form;
        let n = FIELDS.len();
        match key.code {
            KeyCode::Esc => self.quit(),
            KeyCode::Tab | KeyCode::Down => {
                f.cursor = (f.cursor + 1) % n;
                f.fresh = true;
            }
            KeyCode::BackTab | KeyCode::Up => {
                f.cursor = (f.cursor + n - 1) % n;
                f.fresh = true;
            }
            KeyCode::Backspace => {
                f.values[f.cursor].pop();
                f.fresh = false;
            }
            KeyCode::Delete => {
                f.values[f.cursor].clear();
                f.fresh = false;
            }
            KeyCode::Left | KeyCode::Right => {
                let up = key.code == KeyCode::Right;
                let v = &mut f.values[f.cursor];
                match f.cursor {
                    1 => *v = step(&RATES, v.trim().parse().unwrap_or(0), up).to_string(),
                    2 => *v = step(&CONNECTIONS, v.trim().parse().unwrap_or(0), up).to_string(),
                    3 => {
                        let secs = engine::parse_duration(v).map(|d| d.as_secs()).unwrap_or(0);
                        *v = format!("{}s", step(&DURATIONS, secs, up));
                    }
                    _ => {}
                }
                f.fresh = true;
            }
            KeyCode::Char(c) => {
                if f.fresh {
                    f.values[f.cursor].clear();
                    f.fresh = false;
                }
                f.values[f.cursor].push(c);
            }
            KeyCode::Enter => match self.plan_from_form() {
                Ok(plan) => {
                    self.form.error = None;
                    self.settings.last_url = plan.url.clone();
                    self.save_settings();
                    self.pending = Some(plan);
                    self.start_pending();
                }
                Err(e) => self.form.error = Some(e),
            },
            _ => {}
        }
    }

    fn run_key(&mut self, key: KeyEvent) {
        let running = self.run.as_ref().is_some_and(|r| !r.is_finished());
        match key.code {
            KeyCode::Char('q') => self.quit(),
            KeyCode::Esc if running => {
                if let Some(r) = &self.run {
                    r.stop();
                }
            }
            KeyCode::Esc | KeyCode::Char('n') if !running => {
                self.run = None;
                self.screen = Screen::Setup;
            }
            KeyCode::Char('r') if !running => {
                self.pending = self.run.take().map(|r| r.plan);
                self.start_pending();
            }
            KeyCode::Char('t') => {
                self.settings.show_service = !self.settings.show_service;
                self.save_settings();
            }
            KeyCode::Char('e') => self.export(),
            KeyCode::Char('s') => self.open(Screen::Settings),
            KeyCode::Char('?') => self.open(Screen::Welcome),
            _ => {}
        }
    }

    fn export(&mut self) {
        let Some(run) = &self.run else { return };
        let summary = Summary::new(&run.plan, &run.live.lock().unwrap());
        let path = format!("surge-{}.json", run.started_unix);
        self.note = Some(match serde_json::to_string_pretty(&summary) {
            Ok(json) => match std::fs::write(&path, json) {
                Ok(()) => format!("wrote {path}"),
                Err(e) => format!("could not write {path}: {e}"),
            },
            Err(e) => format!("could not export: {e}"),
        });
    }

    fn settings_key(&mut self, key: KeyEvent) {
        let n = SETTINGS.len();
        match key.code {
            KeyCode::Up => self.settings_cursor = (self.settings_cursor + n - 1) % n,
            KeyCode::Down | KeyCode::Tab => self.settings_cursor = (self.settings_cursor + 1) % n,
            KeyCode::Left => self.adjust(false),
            KeyCode::Right | KeyCode::Char(' ') => self.adjust(true),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('s') => {
                self.save_settings();
                self.go_back();
            }
            _ => {}
        }
    }

    fn adjust(&mut self, up: bool) {
        let s = &mut self.settings;
        match self.settings_cursor {
            0 => {
                let i = THEMES.iter().position(|t| *t == s.theme).unwrap_or(0);
                let j = if up {
                    (i + 1) % THEMES.len()
                } else {
                    (i + THEMES.len() - 1) % THEMES.len()
                };
                s.theme = THEMES[j].to_string();
                self.theme = Theme::named(&s.theme);
            }
            1 => {
                s.rate = step(
                    &[
                        0, 100, 500, 1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000,
                    ],
                    s.rate,
                    up,
                )
            }
            2 => s.connections = step(&[1, 10, 25, 50, 100, 200, 500, 1_000], s.connections, up),
            3 => s.duration_secs = step(&[5, 10, 30, 60, 120, 300, 600], s.duration_secs, up),
            4 => {
                s.timeout_ms = step(
                    &[100, 500, 1_000, 2_000, 5_000, 10_000, 30_000],
                    s.timeout_ms,
                    up,
                )
            }
            5 => s.show_service = !s.show_service,
            _ => s.refresh_hz = step(&[5, 10, 20, 30, 60], s.refresh_hz, up),
        }
    }
}

pub fn run_tui(app: &mut App) -> Result<()> {
    let mut terminal = ratatui::init();
    let result = (|| -> Result<()> {
        while !app.quit {
            terminal.draw(|f| ui::draw(f, app))?;
            let wait = Duration::from_millis(1_000 / app.settings.refresh_hz.max(1) as u64);
            if event::poll(wait)?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                app.on_key(key);
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: F2 on the first-run welcome, then closing settings, left
    /// `welcome_seen` false and the command-line run never started.
    #[test]
    fn settings_from_welcome_starts_the_queued_run() {
        let dir = std::env::temp_dir().join(format!("surge-app-{}", std::process::id()));
        // SAFETY: the only test in this binary that reads SURGE_CONFIG.
        unsafe { std::env::set_var("SURGE_CONFIG", dir.join("config.toml")) };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut plan = Plan::new("http://127.0.0.1:9/");
        plan.duration = Duration::from_millis(50);
        let mut app = App::new(rt.handle().clone(), Settings::default(), plan, true);
        assert_eq!(app.screen, Screen::Welcome);

        app.on_key(KeyEvent::from(KeyCode::F(2)));
        app.on_key(KeyEvent::from(KeyCode::Esc));

        assert_eq!(app.screen, Screen::Run);
        assert!(app.run.is_some());
        assert!(app.settings.welcome_seen);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn form_fields_replace_step_and_clear() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let settings = Settings {
            welcome_seen: true,
            ..Settings::default()
        };
        let mut app = App::new(rt.handle().clone(), settings, Plan::new(""), false);
        let key = |app: &mut App, code| app.on_key(KeyEvent::from(code));

        key(&mut app, KeyCode::Tab); // rate, 1000
        key(&mut app, KeyCode::Char('5'));
        key(&mut app, KeyCode::Char('0'));
        assert_eq!(
            app.form.values[1], "50",
            "first key replaces, the next appends"
        );

        key(&mut app, KeyCode::Right);
        assert_eq!(app.form.values[1], "100");

        key(&mut app, KeyCode::Tab); // connections
        key(&mut app, KeyCode::Delete);
        key(&mut app, KeyCode::Char('8'));
        assert_eq!(app.form.values[2], "8");

        key(&mut app, KeyCode::Tab); // duration, 30s
        key(&mut app, KeyCode::Left);
        assert_eq!(app.form.values[3], "15s");
    }
}
