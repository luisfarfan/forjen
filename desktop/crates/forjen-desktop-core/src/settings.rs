//! The desktop's own preferences, in its own directory. FORJEN's settings (the queue's `config.toml`,
//! profiles) are never written from here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// How eagerly sources are read again.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Cadence {
    /// Every few seconds while the screen that shows it is open and the window is in front.
    #[default]
    Live,
    /// Less often: for a laptop on battery or a slow remote.
    Relaxed,
    /// Only when asked (⌘R).
    Manual,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub cadence: Cadence,
    /// The `forjen` binary; empty to look in the usual places.
    pub binary: Option<PathBuf>,
    /// The machines to show besides this one: names this queue declares under `[engine.remotes.NAME]`.
    pub remotes: Vec<String>,
    /// Repositories added by hand, besides the ones the history names.
    pub projects: Vec<PathBuf>,
    /// How many runs of the history to load at first.
    pub history_limit: u32,
    /// The window of the lab's reports, in days.
    pub lab_days: u32,
    /// A fleet manifest, for Governance.
    pub fleet_manifest: Option<PathBuf>,
    /// The repository whose pack lint and policy Governance shows.
    pub governance_repo: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeChoice::System,
            cadence: Cadence::Live,
            binary: None,
            remotes: vec![],
            projects: vec![],
            history_limit: 2000,
            lab_days: 30,
            fleet_manifest: None,
            governance_repo: None,
        }
    }
}

/// The desktop's directory for settings and its record of operations.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FORJEN_DESKTOP_HOME") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/dev.forjen.desktop")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home).join("FORJEN Desktop")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join("forjen-desktop")
    }
}

impl Settings {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join("settings.toml")
    }

    /// Reads the settings; a missing file is the defaults, a damaged one is reported and not overwritten.
    pub fn load(dir: &Path) -> Result<Settings, String> {
        match std::fs::read_to_string(Self::file(dir)) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", Self::file(dir).display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(format!("{}: {e}", Self::file(dir).display())),
        }
    }

    /// Writes atomically: a crash leaves the old file or the new one, never half of one.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let temporary = dir.join(".settings.toml.new");
        std::fs::write(&temporary, text).map_err(|e| format!("{}: {e}", temporary.display()))?;
        std::fs::rename(&temporary, Self::file(dir)).map_err(|e| e.to_string())
    }

    /// The remotes that are valid names, in order, without repeats.
    pub fn machines(&self) -> Vec<crate::request::Machine> {
        let mut seen = Vec::new();
        for name in &self.remotes {
            if let Some(m) = crate::request::Machine::remote(name.trim())
                && !seen.contains(&m)
            {
                seen.push(m);
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_missing_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), Settings::default());
        let settings = Settings { theme: ThemeChoice::Dark, remotes: vec!["legion".into(), "ci-vm".into()], ..Default::default() };
        settings.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), settings);
    }

    #[test]
    fn a_damaged_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file(dir.path()), "theme = [").unwrap();
        assert!(Settings::load(dir.path()).is_err());
    }

    #[test]
    fn invalid_or_repeated_remotes_are_left_out() {
        let settings = Settings { remotes: vec!["legion".into(), "bad name".into(), "legion".into()], ..Default::default() };
        assert_eq!(settings.machines(), [crate::request::Machine::Remote("legion".into())]);
    }
}
