//! What the keyboard, the menus and the command palette can ask for.

use forjen_desktop_core::i18n::spanish;
use forjen_desktop_core::i18n::{later, tr};
use gpui_kit::{Action, App, KeyBinding, actions};
use prism_ui::prelude::IconName;
use serde::Deserialize;

/// The screens, in the order of the menu; a screen inside another ([`Module::parent`]) follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum Module {
    Overview,
    Live,
    Executions,
    Repositories,
    // One repository, opened from the list.
    Quality,
    Pipelines,
    Setup,
    // What the organization gives every repository.
    Organization,
    Governance,
    Machines,
    Time,
    Delivery,
    // The agents and what they are taught.
    Agents,
    Skills,
    Evolution,
    Experiments,
    Settings,
}

impl Module {
    pub const ALL: [Module; 17] = [
        Module::Overview,
        Module::Live,
        Module::Executions,
        Module::Repositories,
        Module::Quality,
        Module::Pipelines,
        Module::Setup,
        Module::Organization,
        Module::Governance,
        Module::Machines,
        Module::Time,
        Module::Delivery,
        Module::Agents,
        Module::Skills,
        Module::Evolution,
        Module::Experiments,
        Module::Settings,
    ];

    /// The pages of one repository, and the ones about all of them.
    pub const OF_A_REPOSITORY: [Module; 3] = [Module::Quality, Module::Pipelines, Module::Setup];
    pub const OF_ALL_REPOSITORIES: [Module; 3] = [Module::Repositories, Module::Organization, Module::Governance];

    /// Each screen's title and icon, in the order of [`Module::ALL`] (the order the enum declares).
    const LOOK: [(&'static str, IconName); 17] = [
        (later("Overview"), IconName::LayoutDashboard),
        (later("Live"), IconName::Play),
        (later("Runs"), IconName::SquareTerminal),
        (later("Repositories"), IconName::Folder),
        (later("Code quality"), IconName::ChartPie),
        ("CI/CD", IconName::GalleryVerticalEnd),
        (later("Setup"), IconName::Settings),
        (later("Standard"), IconName::Building2),
        (later("Packs"), IconName::Inbox),
        (later("Machines"), IconName::HardDrive),
        (later("Where time goes"), IconName::Clock),
        (later("Delivery"), IconName::Calendar),
        (later("Agents"), IconName::Bot),
        (later("Skills"), IconName::BookOpen),
        (later("Skill proposals"), IconName::RefreshCw),
        (later("Experiments"), IconName::FileText),
        (later("Settings"), IconName::Settings),
    ];

    pub fn title(self) -> &'static str {
        tr(Self::LOOK[self as usize].0)
    }

    pub fn icon(self) -> IconName {
        Self::LOOK[self as usize].1
    }

    /// The screen this one is opened from, when it is not in the menu itself.
    pub fn parent(self) -> Option<Module> {
        let inside = self != Module::Repositories && (Self::OF_A_REPOSITORY.contains(&self) || Self::OF_ALL_REPOSITORIES.contains(&self));
        inside.then_some(Module::Repositories)
    }

    /// The menu, in its order.
    pub fn menu() -> impl Iterator<Item = Module> {
        Module::ALL.into_iter().filter(|m| m.parent().is_none())
    }

    /// Other words a person may search the screen by: its names and these, in both languages.
    pub fn also_called(self) -> [&'static str; 4] {
        let english = Self::LOOK[self as usize].0;
        let words = self.words();
        [english, spanish(english), words, spanish(words)]
    }

    fn words(self) -> &'static str {
        match self {
            Module::Repositories => later("projects certification certified proven harness behind drift moved"),
            Module::Quality => later("debt hotspots gate mutation tests"),
            Module::Pipelines => later("pipelines workflows jobs github actions gitlab"),
            Module::Setup => later("adopt adoption stack commands improvement plan rollback"),
            Module::Organization => later("harness tools workspace checkouts worktrees inventory update"),
            Module::Governance => later("fleet versions policy approvals"),
            Module::Time => later("verification performance bottlenecks slow queue waiting flow changes process"),
            Module::Delivery => later("lead time throughput deployment frequency failure rate recovery"),
            _ => "",
        }
    }
}

/// Opens a screen.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct Navigate(pub Module);

/// Opens a run in Executions.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenRun {
    pub machine: String,
    pub id: String,
}

/// Opens Runs on every organization's runs: what the Overview's machine-wide figures count.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenAllRuns;

/// Opens a project.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenProject(pub String);

/// Opens a pack in Governance: its versions, consumers and rollback.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenPack(pub String);

actions!(forjen, [Refresh, TogglePalette, ToggleSidebar, ToggleTheme, Quit, CloseDetail]);

pub const SHELL_CONTEXT: &str = "ForjenShell";

/// The platform's command key: cmd on macOS, ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! primary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! primary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

/// The palette's key, as the toolbar shows it.
#[cfg(target_os = "macos")]
pub const PALETTE_LABEL: &str = "⌘K";
#[cfg(not(target_os = "macos"))]
pub const PALETTE_LABEL: &str = "Ctrl K";

pub fn bind_keys(cx: &mut App) {
    const DIGITS: [&str; 9] =
        [primary!("1"), primary!("2"), primary!("3"), primary!("4"), primary!("5"), primary!("6"), primary!("7"), primary!("8"), primary!("9")];
    let mut bindings = vec![
        KeyBinding::new(primary!("k"), TogglePalette, None),
        KeyBinding::new(primary!("r"), Refresh, None),
        KeyBinding::new(primary!("b"), ToggleSidebar, None),
        KeyBinding::new(primary!("shift-l"), ToggleTheme, None),
        KeyBinding::new(primary!("q"), Quit, None),
        KeyBinding::new(primary!(","), Navigate(Module::Settings), None),
        KeyBinding::new("escape", CloseDetail, Some(SHELL_CONTEXT)),
    ];
    for (key, screen) in DIGITS.iter().zip(Module::menu()) {
        bindings.push(KeyBinding::new(key, Navigate(screen), None));
    }
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    use super::Module;

    #[test]
    fn every_screen_has_its_own_title_in_the_order_it_is_declared() {
        for (i, module) in Module::ALL.iter().enumerate() {
            assert_eq!(*module as usize, i, "{module:?}: ALL follows the declaration, the titles follow ALL");
        }
        assert_eq!(Module::Organization.title(), "Standard");
        assert_eq!(Module::Settings.title(), "Settings");
    }

    #[test]
    fn a_screen_is_in_the_menu_or_inside_one_that_is() {
        assert_eq!(Module::menu().count(), 12);
        for m in Module::ALL {
            assert!(m.parent().is_none_or(|p| p.parent().is_none()), "{m:?}");
        }
        assert_eq!(Module::Quality.parent(), Some(Module::Repositories));
    }
}
