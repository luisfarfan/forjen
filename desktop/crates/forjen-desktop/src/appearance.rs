//! The desktop's appearance settings, as PRISM UI understands them. The settings file keeps plain words
//! (forjen-desktop-core); this is the one place they become PRISM's types, and the one place the window's
//! look is changed: PRISM then re-themes its components and GPUI Kit's widgets together.

use forjen_desktop_core::i18n::{self, later, tr};
use forjen_desktop_core::settings::{Density, Effects, Look, Settings, ThemeChoice};
use gpui_kit::App;
use prism_ui::prelude::{ActivePrism as _, ColorMode, PerformancePolicy, Prism, PrismSettings, Rgba, VisualLanguage};

/// FORJEN's brand seed, an indigo. PRISM derives every accent from it, in each language and contrast,
/// light and dark; it is the only colour the desktop names. It is chosen away from the hues of the
/// statuses (green, amber, red, blue): a selected run must never look failed or warned about, and an
/// orange seed made selections read as red.
pub const BRAND: Rgba = Rgba::hex(0x5E5CE6);

pub fn language(look: Look) -> VisualLanguage {
    match look {
        Look::LiquidGlass => VisualLanguage::LiquidGlass,
        Look::Professional => VisualLanguage::Professional,
        Look::MaterialExpressive => VisualLanguage::MaterialExpressive,
        Look::Minimal => VisualLanguage::Minimal,
    }
}

pub fn color_mode(theme: ThemeChoice) -> ColorMode {
    match theme {
        ThemeChoice::System => ColorMode::System,
        ThemeChoice::Light => ColorMode::Light,
        ThemeChoice::Dark => ColorMode::Dark,
    }
}

pub fn policy(effects: Effects) -> PerformancePolicy {
    match effects {
        Effects::Balanced => PerformancePolicy::Balanced,
        Effects::Performance => PerformancePolicy::Performance,
        Effects::VisualFidelity => PerformancePolicy::VisualFidelity,
    }
}

pub fn density(density: Density) -> prism_ui::Density {
    match density {
        Density::Compact => prism_ui::Density::Compact,
        Density::Regular => prism_ui::Density::Regular,
        Density::Comfortable => prism_ui::Density::Comfortable,
    }
}

/// The looks are PRISM's own names.
pub fn look_name(look: Look) -> &'static str {
    language(look).name()
}

pub fn effects_name(effects: Effects) -> &'static str {
    tr(match effects {
        Effects::Balanced => later("Balanced"),
        Effects::Performance => later("Performance"),
        Effects::VisualFidelity => later("Visual Fidelity"),
    })
}

pub fn effects_hint(effects: Effects) -> &'static str {
    tr(match effects {
        Effects::Balanced => later("Native glass on navigation and floating surfaces; tables, logs and cards stay solid."),
        Effects::Performance => later("No native glass inside the window: the lightest on the GPU and the battery."),
        Effects::VisualFidelity => later("Native glass wherever macOS can draw it; costs more on screens with many cards."),
    })
}

pub fn density_name(d: Density) -> &'static str {
    tr(match d {
        Density::Compact => later("Compact"),
        Density::Regular => later("Regular"),
        Density::Comfortable => later("Comfortable"),
    })
}

/// The PRISM settings the desktop's settings describe.
pub fn prism_settings(s: &Settings) -> PrismSettings {
    PrismSettings::default()
        .language(language(s.look))
        .color_mode(color_mode(s.theme))
        .density(density(s.density))
        .performance_policy(policy(s.effects))
        .brand(BRAND)
}

/// Brings the window's look in step with `s`. Nothing is done when PRISM already has it: an update
/// recomputes the tokens and redraws every window.
pub fn apply(s: &Settings, cx: &mut App) {
    speak(s, cx);
    let wanted = prism_settings(s);
    let current = *cx.prism().settings();
    if (current.language, current.color_mode, current.density, current.performance_policy, current.brand)
        == (wanted.language, wanted.color_mode, wanted.density, wanted.performance_policy, wanted.brand)
    {
        return;
    }
    Prism::update(cx, |current| {
        // Keep what PRISM owns (the accessibility overrides, the system accent); set what the desktop does.
        current.language = wanted.language;
        current.color_mode = wanted.color_mode;
        current.density = wanted.density;
        current.performance_policy = wanted.performance_policy;
        current.brand = wanted.brand;
    });
}

/// Says the window's words in the language chosen: the menu, the widgets' own words and every screen,
/// drawn again. Nothing is done when the window already speaks it.
fn speak(s: &Settings, cx: &mut App) {
    let wanted = i18n::resolve(s.language);
    if i18n::lang() == wanted {
        return;
    }
    i18n::set(wanted);
    gpui_kit::component::set_locale(wanted.code());
    crate::set_menu(cx);
    cx.refresh_windows();
}

/// Changes the desktop's settings with `edit`, saves them and brings the window in step; a change of
/// cadence takes effect at once, and only it reschedules the reads. A save that fails is said in the
/// status bar, as every other one; the window follows the choice anyway.
pub fn change(hub: &gpui_kit::Entity<crate::hub::Hub>, cx: &mut App, edit: impl FnOnce(&mut Settings)) {
    let settings = hub.update(cx, |hub, cx| {
        let cadence = hub.settings.cadence;
        edit(&mut hub.settings);
        hub.settings_problem = hub.settings.save(&hub.dir).err();
        if hub.settings.cadence != cadence {
            hub.schedule(cx);
        }
        cx.notify();
        hub.settings.clone()
    });
    apply(&settings, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_names_a_distinct_prism_value() {
        let mut languages: Vec<_> = Look::ALL.iter().map(|l| language(*l).slug()).collect();
        let mut all: Vec<_> = VisualLanguage::ALL.iter().map(|l| l.slug()).collect();
        languages.sort_unstable();
        all.sort_unstable();
        assert_eq!(languages, all);
        let policies: Vec<_> = Effects::ALL.iter().map(|e| policy(*e)).collect();
        assert_eq!(policies, [PerformancePolicy::Balanced, PerformancePolicy::Performance, PerformancePolicy::VisualFidelity]);
        let densities: Vec<_> = Density::ALL.iter().map(|d| density(*d)).collect();
        assert_eq!(densities, prism_ui::Density::ALL);
    }

    #[test]
    fn the_defaults_are_liquid_glass_balanced_with_the_brand() {
        let p = prism_settings(&Settings::default());
        assert_eq!(p.language, VisualLanguage::LiquidGlass);
        assert_eq!(p.performance_policy, PerformancePolicy::Balanced);
        assert_eq!(p.color_mode, ColorMode::System);
        assert_eq!(p.brand, Some(BRAND));
    }
}
