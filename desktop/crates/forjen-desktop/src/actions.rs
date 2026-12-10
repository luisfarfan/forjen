//! What the keyboard, the menus and the command palette can ask for.

use gpui_kit::{Action, App, KeyBinding, actions};
use prism_ui::prelude::IconName;
use serde::Deserialize;

/// The screens, in the order of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum Module {
    Overview,
    Projects,
    Executions,
    Machines,
    Quality,
    Agents,
    Skills,
    Governance,
    Pipelines,
    Performance,
    Evolution,
    Flow,
    Delivery,
    Organization,
    Settings,
}

impl Module {
    pub const ALL: [Module; 15] = [
        Module::Overview,
        Module::Projects,
        Module::Executions,
        Module::Machines,
        Module::Quality,
        Module::Agents,
        Module::Skills,
        Module::Governance,
        Module::Pipelines,
        Module::Performance,
        Module::Evolution,
        Module::Flow,
        Module::Delivery,
        Module::Organization,
        Module::Settings,
    ];

    /// Each screen's title and icon, in the order of [`Module::ALL`] (the order the enum declares).
    const LOOK: [(&'static str, IconName); 15] = [
        ("Overview", IconName::LayoutDashboard),
        ("Projects", IconName::Folder),
        ("Executions", IconName::SquareTerminal),
        ("Machines", IconName::Cpu),
        ("Code Quality", IconName::ChartPie),
        ("Agents", IconName::Bot),
        ("Skills", IconName::BookOpen),
        ("Governance", IconName::Building2),
        ("Pipelines", IconName::GalleryVerticalEnd),
        ("Performance Lab", IconName::Network),
        ("Skill Evolution", IconName::RefreshCw),
        ("Verification Flow", IconName::Map),
        ("Delivery", IconName::Calendar),
        ("Organization", IconName::Users),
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
            _ => None,
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            Module::Overview | Module::Projects | Module::Executions | Module::Machines => "Operate",
            Module::Quality | Module::Agents | Module::Skills | Module::Governance | Module::Pipelines => "Understand",
            Module::Performance | Module::Evolution | Module::Flow | Module::Delivery => "Improve",
            Module::Organization => "Organization",
            Module::Settings => "",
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
    for (key, module) in DIGITS.iter().zip(Module::ALL.iter()) {
        bindings.push(KeyBinding::new(key, Navigate(*module), None));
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
        assert_eq!(Module::Organization.title(), "Organization");
        assert_eq!(Module::Settings.title(), "Settings");
    }
}
