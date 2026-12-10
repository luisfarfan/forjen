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

    pub fn title(self) -> &'static str {
        match self {
            Module::Overview => "Overview",
            Module::Projects => "Projects",
            Module::Executions => "Executions",
            Module::Machines => "Machines",
            Module::Quality => "Code Quality",
            Module::Agents => "Agents",
            Module::Skills => "Skills",
            Module::Governance => "Governance",
            Module::Pipelines => "Pipelines",
            Module::Flow => "Verification Flow",
            Module::Delivery => "Delivery",
            Module::Performance => "Performance Lab",
            Module::Evolution => "Skill Evolution",
            Module::Organization => "Organization",
            Module::Settings => "Settings",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Module::Overview => IconName::LayoutDashboard,
            Module::Projects => IconName::Folder,
            Module::Executions => IconName::SquareTerminal,
            Module::Machines => IconName::Cpu,
            Module::Quality => IconName::ChartPie,
            Module::Agents => IconName::Bot,
            Module::Skills => IconName::BookOpen,
            Module::Governance => IconName::Building2,
            Module::Pipelines => IconName::GalleryVerticalEnd,
            Module::Flow => IconName::Map,
            Module::Delivery => IconName::Calendar,
            Module::Performance => IconName::Network,
            Module::Evolution => IconName::RefreshCw,
            Module::Organization => IconName::Users,
            Module::Settings => IconName::Settings,
        }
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
