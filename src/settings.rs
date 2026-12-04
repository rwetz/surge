// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! User settings, saved as TOML in the platform config folder
//! (`SURGE_CONFIG` overrides the path). Loading never fails: a missing or
//! broken file gives the defaults plus a warning, and out-of-range numbers are
//! clamped. Saving writes a temp file and renames it over the old one.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme::THEMES;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `titanium` or `terminal`.
    pub theme: String,
    /// Default requests per second for a new run; 0 means as fast as possible.
    pub rate: u64,
    pub connections: usize,
    pub duration_secs: u64,
    pub timeout_ms: u64,
    /// Draw service time (from send, not from due time) next to latency.
    pub show_service: bool,
    /// Screen redraws per second.
    pub refresh_hz: u32,
    /// Set once the welcome screen has been dismissed.
    pub welcome_seen: bool,
    /// The last URL tested, prefilled on the new-run form.
    pub last_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "titanium".into(),
            rate: 1_000,
            connections: 50,
            duration_secs: 30,
            timeout_ms: 10_000,
            show_service: true,
            refresh_hz: 20,
            welcome_seen: false,
            last_url: "http://127.0.0.1:8080/".into(),
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("SURGE_CONFIG") {
            return Some(PathBuf::from(p));
        }
        dirs::config_dir().map(|d| d.join("surge").join("config.toml"))
    }

    /// Returns the settings and, when the file could not be used, why.
    pub fn load_from(path: &Path) -> (Self, Option<String>) {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                return (
                    Self::default(),
                    Some(format!("could not read {}: {e}", path.display())),
                );
            }
        };
        match toml::from_str::<Settings>(&text) {
            Ok(s) => (s.clamped(), None),
            Err(e) => (
                Self::default(),
                Some(format!(
                    "ignored {} (using defaults): {}",
                    path.display(),
                    e.message()
                )),
            ),
        }
    }

    pub fn load() -> (Self, Option<String>) {
        match Self::path() {
            Some(p) => Self::load_from(&p),
            None => (Self::default(), None),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(
            &tmp,
            toml::to_string_pretty(self).map_err(std::io::Error::other)?,
        )?;
        fs::rename(tmp, path)
    }

    pub fn clamped(mut self) -> Self {
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = Self::default().theme;
        }
        self.rate = self.rate.min(10_000_000);
        self.connections = self.connections.clamp(1, 10_000);
        self.duration_secs = self.duration_secs.clamp(1, 24 * 3_600);
        self.timeout_ms = self.timeout_ms.clamp(10, 600_000);
        self.refresh_hz = self.refresh_hz.clamp(1, 60);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_files_fall_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("surge-settings-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");

        fs::write(&path, "rate = \"fast\"").unwrap();
        let (s, warn) = Settings::load_from(&path);
        assert_eq!(s, Settings::default());
        assert!(warn.is_some());

        fs::write(&path, "connections = 0\ntheme = \"neon\"\nrate = 42").unwrap();
        let (s, warn) = Settings::load_from(&path);
        assert!(warn.is_none());
        assert_eq!(
            (s.connections, s.theme.as_str(), s.rate),
            (1, "titanium", 42)
        );

        let _ = fs::remove_dir_all(dir);
    }
}
