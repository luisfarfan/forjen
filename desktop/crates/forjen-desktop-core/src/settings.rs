//! The desktop's own preferences, in its own directory. FORJEN's settings (the queue's `config.toml`,
//! profiles) are never written from here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::trf;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// The language of the window's own words.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// The Mac's.
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
}

/// The visual language of the window (PRISM UI's four). Kept as words so the file reads plainly and an
/// unknown value is refused, not guessed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    #[default]
    LiquidGlass,
    Professional,
    MaterialExpressive,
    Minimal,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::LiquidGlass, Look::Professional, Look::MaterialExpressive, Look::Minimal];
}

/// Where native materials are worth their cost: PRISM UI's performance policies.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Effects {
    /// Native glass on navigation, toolbars and floating surfaces; never on repeated content.
    #[default]
    Balanced,
    /// No native glass inside the window: for a laptop on battery or an older Mac.
    Performance,
    /// Native glass wherever the platform can.
    VisualFidelity,
}

impl Effects {
    pub const ALL: [Effects; 3] = [Effects::Balanced, Effects::Performance, Effects::VisualFidelity];
}

/// How much fits on a screen.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    Compact,
    #[default]
    Regular,
    Comfortable,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Compact, Density::Regular, Density::Comfortable];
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

/// An organization the person told the desktop about: its name and its harness root. FORJEN offers no
/// command that lists organizations, so they are named here; nothing of FORJEN's is read to find them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct OrgEntry {
    pub name: String,
    /// The harness root (`harness.toml`), where `forjen harness status|plan` run.
    pub harness: Option<PathBuf>,
    /// The directory of its experiments (`*.toml`), chosen by the person: `lab experiments DIR`.
    pub experiments: Option<PathBuf>,
}

impl OrgEntry {
    pub fn org(&self) -> Option<crate::request::Org> {
        crate::request::Org::new(&self.name).ok()
    }
}

/// Organizations as typed in Settings: `name=/harness/root`, separated by commas or new lines; a name
/// alone has no harness root yet. What was chosen for a name before (its experiments) is kept. A comma
/// inside a path cannot be told from one between two entries: `acme=/x/a,b` is refused rather than read
/// as a second organization `b`.
pub fn parse_orgs(text: &str, before: &[OrgEntry]) -> Result<Vec<OrgEntry>, String> {
    let mut list: Vec<OrgEntry> = Vec::new();
    for raw in text.split('\n') {
        let mut previous_root = false;
        for part in raw.split(',') {
            if previous_root && !part.is_empty() && !part.starts_with(char::is_whitespace) && !part.contains('=') {
                return Err(trf!(
                    "{line}: a harness root cannot contain a comma here; leave a space after a comma between two organizations",
                    line = raw.trim()
                ));
            }
            previous_root = part.contains('=') && !part.trim_end().ends_with('=');
        }
    }
    for item in text.split([',', '\n']).map(str::trim).filter(|i| !i.is_empty()) {
        let (name, root) = item.split_once('=').map_or((item, ""), |(n, r)| (n.trim(), r.trim()));
        crate::request::Org::new(name)?;
        let harness = match root {
            "" => None,
            r if Path::new(r).is_absolute() => Some(PathBuf::from(r)),
            r => return Err(trf!("{path}: the harness root of {name} must be an absolute path", path = r, name = name)),
        };
        if list.iter().any(|o| o.name == name) {
            return Err(trf!("{name} is named twice", name = name));
        }
        let experiments = before.iter().find(|o| o.name == name).and_then(|o| o.experiments.clone());
        list.push(OrgEntry { name: name.to_owned(), harness, experiments });
    }
    Ok(list)
}

/// The organizations as Settings shows them, the form [`parse_orgs`] reads.
pub fn orgs_text(list: &[OrgEntry]) -> String {
    let item = |o: &OrgEntry| o.harness.as_ref().map_or_else(|| o.name.clone(), |h| format!("{}={}", o.name, h.display()));
    list.iter().map(item).collect::<Vec<_>>().join(", ")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
    pub theme: ThemeChoice,
    pub look: Look,
    pub effects: Effects,
    pub density: Density,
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
    /// The organizations Organization can show, each read with `FORJEN_ORG` set to it.
    pub organizations: Vec<OrgEntry>,
    /// Organizations were named once (by the person or found): an empty list after that is the person's
    /// choice, and the desktop does not fill it again by itself.
    pub organizations_named: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: Language::System,
            theme: ThemeChoice::System,
            look: Look::LiquidGlass,
            effects: Effects::Balanced,
            density: Density::Regular,
            cadence: Cadence::Live,
            binary: None,
            remotes: vec![],
            projects: vec![],
            history_limit: 2000,
            lab_days: 30,
            fleet_manifest: None,
            governance_repo: None,
            organizations: vec![],
            organizations_named: false,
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
            Ok(text) => toml::from_str::<Settings>(&text).map_err(|e| format!("{}: {e}", Self::file(dir).display())).map(|mut s| {
                s.organizations_named |= !s.organizations.is_empty();
                s
            }),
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
    fn the_appearance_round_trips_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            language: Language::Spanish,
            look: Look::MaterialExpressive,
            effects: Effects::Performance,
            density: Density::Compact,
            ..Default::default()
        };
        settings.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(Settings::file(dir.path())).unwrap();
        assert!(text.contains("look = \"material-expressive\""), "{text}");
        assert!(text.contains("effects = \"performance\""), "{text}");
        assert!(text.contains("density = \"compact\""), "{text}");
        assert!(text.contains("language = \"es\""), "{text}");
        assert_eq!(Settings::load(dir.path()).unwrap(), settings);
    }

    #[test]
    fn a_file_written_before_the_appearance_existed_keeps_its_values_and_gets_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file(dir.path()), "theme = \"dark\"\ncadence = \"relaxed\"\n").unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!((s.theme, s.cadence), (ThemeChoice::Dark, Cadence::Relaxed));
        assert_eq!((s.look, s.effects, s.density), (Look::LiquidGlass, Effects::Balanced, Density::Regular));
        assert_eq!(s.language, Language::System);
    }

    #[test]
    fn an_unknown_look_is_reported_not_guessed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file(dir.path()), "look = \"neon\"\n").unwrap();
        assert!(Settings::load(dir.path()).is_err());
    }

    #[test]
    fn a_damaged_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file(dir.path()), "theme = [").unwrap();
        assert!(Settings::load(dir.path()).is_err());
    }

    #[test]
    fn organizations_are_typed_as_names_and_harness_roots() {
        let before = [OrgEntry { name: "acme".into(), harness: None, experiments: Some("/e".into()) }];
        let list = parse_orgs("acme=/work/acme-harness,\n beta", &before).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].harness.as_deref(), Some(Path::new("/work/acme-harness")));
        assert_eq!(list[0].experiments.as_deref(), Some(Path::new("/e")), "what was chosen for acme is kept");
        assert_eq!((list[1].name.as_str(), list[1].harness.as_ref()), ("beta", None));
        assert_eq!(orgs_text(&list), "acme=/work/acme-harness, beta");
        assert_eq!(parse_orgs(&orgs_text(&list), &before).unwrap(), list, "what is shown reads back the same");
        assert!(parse_orgs("Acme=/x", &[]).is_err(), "not a name FORJEN accepts");
        assert!(parse_orgs("acme=relative", &[]).is_err());
        assert!(parse_orgs("acme=/a, acme=/b", &[]).is_err());
        assert!(parse_orgs("  ", &[]).unwrap().is_empty());
        assert!(parse_orgs("acme=/x/a,b", &[]).is_err(), "a comma in a path is refused, never a second organization");
        assert_eq!(parse_orgs("acme=/x/a, b", &[]).unwrap().len(), 2, "a comma and a space separate two");
    }

    #[test]
    fn organizations_round_trip_in_the_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let org = OrgEntry { name: "acme".into(), harness: Some("/h".into()), experiments: Some("/e".into()) };
        let settings = Settings { organizations: vec![org], ..Default::default() };
        settings.save(dir.path()).unwrap();
        let read = Settings::load(dir.path()).unwrap();
        assert!(read.organizations_named, "a file that names organizations has named them");
        assert_eq!(read, Settings { organizations_named: true, ..settings });
        // Emptied by the person afterwards: still named, so nothing fills it again by itself.
        let emptied = Settings { organizations: vec![], organizations_named: true, ..Default::default() };
        emptied.save(dir.path()).unwrap();
        assert!(Settings::load(dir.path()).unwrap().organizations_named);
    }

    #[test]
    fn invalid_or_repeated_remotes_are_left_out() {
        let settings = Settings { remotes: vec!["legion".into(), "bad name".into(), "legion".into()], ..Default::default() };
        assert_eq!(settings.machines(), [crate::request::Machine::Remote("legion".into())]);
    }
}
