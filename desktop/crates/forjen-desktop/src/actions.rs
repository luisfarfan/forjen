//! What the keyboard, the menus and the command palette can ask for.

use gpui_kit::{Action, App, KeyBinding, actions};
use prism_ui::prelude::IconName;
use serde::Deserialize;

/// The screens, grouped by the pillar they serve (see [`Area`]), in the order of their tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum Module {
    Overview,
    // Foundation: the standard and what each repository receives.
    Organization,
    Projects,
    Governance,
    Skills,
    Pipelines,
    // Assurance: proof on the exact tree.
    Certification,
    Quality,
    // Engineering Flow: from a plan to an integrated change.
    Flow,
    Delivery,
    Agents,
    // Efficiency: what verifying costs and where it waits.
    Executions,
    Machines,
    Performance,
    Bottlenecks,
    // Evolution: the standard changed on evidence.
    Evolution,
    Experiments,
    Settings,
}

impl Module {
    pub const ALL: [Module; 18] = [
        Module::Overview,
        Module::Organization,
        Module::Projects,
        Module::Governance,
        Module::Skills,
        Module::Pipelines,
        Module::Certification,
        Module::Quality,
        Module::Flow,
        Module::Delivery,
        Module::Agents,
        Module::Executions,
        Module::Machines,
        Module::Performance,
        Module::Bottlenecks,
        Module::Evolution,
        Module::Experiments,
        Module::Settings,
    ];

    /// Each screen's title and icon, in the order of [`Module::ALL`] (the order the enum declares).
    const LOOK: [(&'static str, IconName); 18] = [
        ("Overview", IconName::LayoutDashboard),
        ("Harness", IconName::Building2),
        ("Repositories", IconName::Folder),
        ("Packs & fleet", IconName::Inbox),
        ("Skills", IconName::BookOpen),
        ("Pipelines", IconName::GalleryVerticalEnd),
        ("Certification", IconName::CircleCheck),
        ("Code quality", IconName::ChartPie),
        ("Verification", IconName::Map),
        ("Delivery", IconName::Calendar),
        ("Agents", IconName::Bot),
        ("Runs", IconName::SquareTerminal),
        ("Machines", IconName::HardDrive),
        ("Performance", IconName::Network),
        ("Bottlenecks", IconName::TriangleAlert),
        ("Skill proposals", IconName::RefreshCw),
        ("Experiments", IconName::FileText),
        ("Settings", IconName::Settings),
    ];

    pub fn title(self) -> &'static str {
        Self::LOOK[self as usize].0
    }

    pub fn icon(self) -> IconName {
        Self::LOOK[self as usize].1
    }

    /// The document a screen is drawn from when not every FORJEN offers it, and the version that does.
    pub fn needs(self) -> Option<(&'static str, &'static str)> {
        match self {
            Module::Performance | Module::Evolution => Some(("lab-report", "0.4")),
            Module::Flow => Some(("flow-report", "0.6")),
            Module::Delivery => Some(("velocity-report", "0.6")),
            Module::Pipelines => Some(("pipeline-map", "0.6")),
            Module::Organization | Module::Bottlenecks | Module::Experiments => Some(("harness-report", "0.5")),
            _ => None,
        }
    }

    /// The pillar the screen serves.
    pub fn area(self) -> Area {
        match self {
            Module::Overview => Area::Overview,
            Module::Organization | Module::Projects | Module::Governance | Module::Skills | Module::Pipelines => Area::Foundation,
            Module::Certification | Module::Quality => Area::Assurance,
            Module::Flow | Module::Delivery | Module::Agents => Area::Flow,
            Module::Executions | Module::Machines | Module::Performance | Module::Bottlenecks => Area::Efficiency,
            Module::Evolution | Module::Experiments => Area::Evolution,
            Module::Settings => Area::Settings,
        }
    }
}

/// The sidebar: the constitution's four pillars, with an overview before them and the settings after.
/// Each groups screens ([`Module`]); an area is never stored apart from the screen in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum Area {
    Overview,
    Foundation,
    Assurance,
    Flow,
    Efficiency,
    Evolution,
    Settings,
}

impl Area {
    pub const ALL: [Area; 7] = [Area::Overview, Area::Foundation, Area::Assurance, Area::Flow, Area::Efficiency, Area::Evolution, Area::Settings];

    pub fn title(self) -> &'static str {
        match self {
            Area::Overview => "Overview",
            Area::Foundation => "Foundation",
            Area::Assurance => "Assurance",
            Area::Flow => "Engineering Flow",
            Area::Efficiency => "Efficiency",
            Area::Evolution => "Evolution",
            Area::Settings => "Settings",
        }
    }

    /// The question the area answers, said under its name.
    pub fn question(self) -> &'static str {
        match self {
            Area::Overview => "How is our engineering, and what needs attention?",
            Area::Foundation => "What standard each repository receives, from where, and what an update would change.",
            Area::Assurance => "Which changes are proven on their exact tree, and what made things worse.",
            Area::Flow => "How a change goes from a plan to an integrated commit, and what verifying it took.",
            Area::Efficiency => "Where verification waits, runs, fails and repeats, and on which machine.",
            Area::Evolution => "What was tried, what it changed, and what to improve next, on evidence.",
            Area::Settings => "This desktop: the binary, the organizations, the machines and the look.",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Area::Overview => IconName::LayoutDashboard,
            Area::Foundation => IconName::Building2,
            Area::Assurance => IconName::CircleCheck,
            Area::Flow => IconName::Map,
            Area::Efficiency => IconName::Cpu,
            Area::Evolution => IconName::RefreshCw,
            Area::Settings => IconName::Settings,
        }
    }

    /// Its screens, in the order of its tabs.
    pub fn modules(self) -> impl Iterator<Item = Module> {
        Module::ALL.into_iter().filter(move |m| m.area() == self)
    }
}

/// Opens a screen.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct Navigate(pub Module);

/// Opens an area at the screen last shown in it.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenArea(pub Area);

/// Opens a run in Executions.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = forjen, no_json)]
pub struct OpenRun {
    pub machine: String,
    pub id: String,
}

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
    for (key, area) in DIGITS.iter().zip(Area::ALL.iter()) {
        bindings.push(KeyBinding::new(key, OpenArea(*area), None));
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
        assert_eq!(Module::Organization.title(), "Harness");
        assert_eq!(Module::Settings.title(), "Settings");
    }

    #[test]
    fn every_screen_belongs_to_one_area_and_every_area_has_a_screen() {
        use super::Area;
        let mut seen = 0;
        for area in Area::ALL {
            let screens: Vec<Module> = area.modules().collect();
            assert!(!screens.is_empty(), "{area:?} has no screen");
            assert!(screens.iter().all(|m| m.area() == area));
            seen += screens.len();
        }
        assert_eq!(seen, Module::ALL.len(), "each screen is in exactly one area");
    }
}
