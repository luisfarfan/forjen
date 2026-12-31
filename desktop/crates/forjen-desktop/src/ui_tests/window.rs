//! The window itself: opened again, its look, its language and the way to its screens.

use super::*;

#[gpui_kit::test]
fn opening_the_app_again_opens_a_window_only_when_none_is_left(cx: &mut TestAppContext) {
    let asked = |cx: &mut TestAppContext| {
        let mut opened = false;
        cx.update(|cx| crate::reopen(|_| opened = true, cx));
        opened
    };
    let o = open(cx, recorded());
    assert!(!asked(cx), "its window is open");
    cx.update_window(o.window.into(), |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    assert!(asked(cx), "its window was closed");
}

#[gpui_kit::test]
fn the_appearance_chosen_reaches_prism_and_is_kept(cx: &mut TestAppContext) {
    use forjen_desktop_core::settings::{Density, Effects, Look, Settings, ThemeChoice};
    use prism_ui::prelude::{ActivePrism as _, PerformancePolicy, VisualLanguage};
    let o = open(cx, recorded());
    cx.update(|cx| {
        crate::appearance::change(&o.hub, cx, |s| {
            s.look = Look::Minimal;
            s.theme = ThemeChoice::Dark;
            s.effects = Effects::Performance;
            s.density = Density::Compact;
        })
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let prism = cx.prism();
        assert_eq!(prism.language(), VisualLanguage::Minimal);
        assert!(prism.is_dark());
        assert_eq!(prism.settings().performance_policy, PerformancePolicy::Performance);
        assert_eq!(prism.settings().density, prism_ui::Density::Compact);
        assert_eq!(prism.settings().brand, Some(crate::appearance::BRAND));
    });
    let dir = o.hub.read_with(cx, |hub, _| hub.dir.clone());
    let saved = Settings::load(&dir).unwrap();
    assert_eq!((saved.look, saved.theme, saved.effects, saved.density), (Look::Minimal, ThemeChoice::Dark, Effects::Performance, Density::Compact));
}

#[gpui_kit::test]
fn the_language_chosen_changes_the_window_at_once_and_is_kept(cx: &mut TestAppContext) {
    use forjen_desktop_core::i18n::{self, Lang};
    use forjen_desktop_core::settings::{Language, Settings};
    let o = open(cx, recorded_lab());
    let dir = o.hub.read_with(cx, |hub, _| hub.dir.clone());
    for (chosen, spoken) in [(Language::Spanish, Lang::Spanish), (Language::English, Lang::English)] {
        cx.update(|cx| crate::appearance::change(&o.hub, cx, |s| s.language = chosen));
        cx.run_until_parked();
        assert_eq!((i18n::lang(), Settings::load(&dir).unwrap().language), (spoken, chosen));
        for module in Module::ALL {
            navigate(cx, &o, module);
        }
    }
}

#[gpui_kit::test]
fn every_screen_draws_in_every_look_light_and_dark(cx: &mut TestAppContext) {
    use forjen_desktop_core::settings::{Look, ThemeChoice};
    let o = open(cx, recorded_lab());
    for look in Look::ALL {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
            cx.update(|cx| crate::appearance::change(&o.hub, cx, |s| (s.look, s.theme) = (look, theme)));
            cx.run_until_parked();
            for module in Module::ALL {
                navigate(cx, &o, module);
                o.hub.read_with(cx, |hub, _| assert_eq!(hub.module, module, "{look:?} {theme:?}"));
            }
        }
    }
}

#[test]
fn a_screen_is_found_by_its_words_in_both_languages() {
    let words = crate::actions::Module::Organization.also_called();
    for word in ["Standard", "Estándar", "harness", "arnés"] {
        assert!(words.iter().any(|w| w.contains(word)), "{word} is not among {words:?}");
    }
}
