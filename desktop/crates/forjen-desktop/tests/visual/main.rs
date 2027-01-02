//! Every screen, drawn offscreen over demo answers and audited: text cut or overlapping, controls cut or
//! without a name, contrast measured on the pixels. `cargo test --test visual` writes the captures and
//! `report.json` to `target/prism-visual/forjen-desktop/`. `FORJEN_SCREEN=Live` draws only that one.

mod cards;
mod demo;
mod time;

use std::sync::Arc;
use std::time::{Duration, Instant};

use forjen_desktop::actions::{Module, Navigate};
use forjen_desktop::hub::Hub;
use forjen_desktop::shell::Shell;
use forjen_desktop::state::time::{Fold, toggle};
use forjen_desktop_core::i18n;
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::settings::{Language, Look, Settings, ThemeChoice};
use gpui_kit::base::Root;
use gpui_kit::{App, AppContext, ElementId, Entity};
use prism_ui::prelude::{ColorMode, Prism, VisualLanguage};
use prism_visual::{Scene, Stage};

use cards::Suite;

fn main() {
    if !prism_visual::supported() {
        println!("forjen-desktop: skipped, captures need the macOS renderer");
        return;
    }
    // What is drawn does not depend on the language of the machine.
    i18n::isolate();
    let only = std::env::var("FORJEN_SCREEN").ok();
    let mut suite = Suite::new("forjen-desktop");
    let glass = |mode| Scene::new(VisualLanguage::LiquidGlass, mode);
    let full = [
        glass(ColorMode::Dark).size(1320., 860.),
        glass(ColorMode::Light).size(1320., 860.),
        // The smallest window the app allows.
        glass(ColorMode::Dark).size(960., 600.),
    ];
    let looks = [
        Scene::new(VisualLanguage::Professional, ColorMode::Dark).size(1320., 860.),
        Scene::new(VisualLanguage::MaterialExpressive, ColorMode::Light).size(1320., 860.),
        Scene::new(VisualLanguage::Minimal, ColorMode::Light).size(1320., 860.),
    ];
    for module in Module::ALL.into_iter().filter(|m| only.as_ref().is_none_or(|o| *o == format!("{m:?}"))) {
        let every_look = matches!(module, Module::Overview | Module::Executions | Module::Live | Module::Repositories);
        for scene in full.into_iter().chain(looks.into_iter().filter(|_| every_look)) {
            draw(&mut suite, module, scene, Language::English);
        }
        // Spanish is longer: every screen in it, at the usual size and at the narrowest.
        for scene in [full[0], full[2]] {
            draw(&mut suite, module, scene, Language::Spanish);
        }
    }
    // From what repeats to a skill: nothing yet, a lot, and a FORJEN that cannot say.
    for module in [Module::Skills, Module::Evolution].into_iter().filter(|m| only.as_ref().is_none_or(|o| *o == format!("{m:?}"))) {
        for state in [demo::Skills::Empty, demo::Skills::Many, demo::Skills::Old] {
            for (scene, language, said) in [(full[0], Language::Spanish, "-es"), (full[1], Language::English, "")] {
                draw_state(&mut suite, module, state, scene, language, said);
            }
        }
    }
    if only.as_ref().is_none_or(|o| o == "Time") {
        draw_time(&mut suite, full);
    }
    // A title someone wrote as a paragraph: whole in its card, and beside it what the card says of it.
    let titled = [Module::Evolution, Module::Skills, Module::Pipelines, Module::Experiments];
    for module in titled.into_iter().filter(|m| only.as_ref().is_none_or(|o| *o == format!("{m:?}"))) {
        draw_long_titles(&mut suite, module, [full[1].size(1320., 1900.), full[2].size(960., 1900.)]);
    }
    if only.is_none() {
        // FORJEN does not answer: nothing made up, and what to do about it.
        for module in [Module::Overview, Module::Executions, Module::Machines] {
            let mut app = Opened::new(full[0], Default::default(), Language::English);
            app.show(module);
            suite.check_stage(&format!("silent-{module:?}").to_lowercase(), &mut app.stage);
        }
    }
    // Another machine could not be read: FORJEN's words, whole, and where the way to it is written.
    for module in [Module::Overview, Module::Machines].into_iter().filter(|m| only.as_ref().is_none_or(|o| *o == format!("{m:?}"))) {
        for (scene, language, said) in [(full[0], Language::Spanish, "-es"), (full[1], Language::English, ""), (full[2], Language::Spanish, "-es")] {
            let mut app = Opened::new(scene.size(scene.width, 1300.), demo::gateway_with_an_unread_machine(), language);
            // Other machines are read when their screen opens, and then only now and then.
            app.show(Module::Machines);
            app.show(module);
            suite.check_stage(&(format!("unread-{module:?}").to_lowercase() + said), &mut app.stage);
        }
    }
    suite.finish();
}

/// A screen as it opens, and what one click further shows where there is room to judge it.
fn draw(suite: &mut Suite, module: Module, scene: Scene, language: Language) {
    let mut app = Opened::new(scene, demo::gateway(), language);
    let said = if language == Language::Spanish { "-es" } else { "" };
    app.show(module);
    if module == Module::Live {
        app.wait_for(("live-row", 0usize).into());
    }
    suite.check_stage(&(format!("{module:?}").to_lowercase() + said), &mut app.stage);
    if scene.width < 1000. {
        return;
    }
    if module == Module::Executions {
        app.hub(|hub, cx| hub.select_run(Machine::Local, demo::FAILED.into(), cx));
        suite.check_stage(&format!("executions-detail{said}"), &mut app.stage);
        app.click("run-log".into());
        app.click("run-technical".into());
        suite.check_stage(&format!("executions-detail-open{said}"), &mut app.stage);
    }
    if module == Module::Repositories {
        app.click(("needs", 1usize).into());
        suite.check_stage(&format!("repositories-detail{said}"), &mut app.stage);
        app.click("repositories-all".into());
        app.click(("quiet", 0usize).into());
        suite.check_stage(&format!("repositories-detail-in-order{said}"), &mut app.stage);
    }
    if module == Module::Live {
        app.click(("live-row", 0usize).into());
        suite.check_stage(&format!("live-detail{said}"), &mut app.stage);
    }
}

/// A screen of the skills in a state the usual demo is not in.
fn draw_state(suite: &mut Suite, module: Module, state: demo::Skills, scene: Scene, language: Language, said: &str) {
    let mut app = Opened::new(scene.size(1320., 1900.), demo::gateway_with(state), language);
    app.show(module);
    suite.check_stage(&(format!("{module:?}-{state:?}").to_lowercase() + said), &mut app.stage);
    if module != Module::Skills || !matches!(state, demo::Skills::Many) {
        return;
    }
    app.click("opportunities-more".into());
    suite.check_stage(&format!("skills-many-all{said}"), &mut app.stage);
    // The narrowest window, tall enough to see the whole list.
    let mut app = Opened::new(scene.size(960., 1300.), demo::gateway_with(state), language);
    app.show(module);
    suite.check_stage(&format!("skills-many{said}"), &mut app.stage);
}

/// Where time goes: each state its data can be in, whole, and its detail open.
fn draw_time(suite: &mut Suite, [dark, light, narrow]: [Scene; 3]) {
    let scenes = [(dark, Language::Spanish, "-es"), (light, Language::English, ""), (narrow, Language::Spanish, "-es")];
    for state in time::State::ALL {
        for (scene, language, said) in scenes {
            let mut app = Opened::new(scene.size(scene.width, 1300.), time::gateway_with(state), language);
            app.show(Module::Time);
            suite.check_stage(&(format!("time-{state:?}").to_lowercase() + said), &mut app.stage);
            if matches!(state, time::State::Many) {
                app.click("time-more".into());
                suite.check_stage(&format!("time-many-all{said}"), &mut app.stage);
            }
        }
    }
    for (scene, language, said) in scenes {
        let mut app = Opened::new(scene.size(scene.width, 4200.), demo::gateway(), language);
        app.show(Module::Time);
        app.hub(|hub, cx| Fold::ALL.into_iter().for_each(|fold| toggle(hub, fold, cx)));
        suite.check_stage(&format!("time-open{said}"), &mut app.stage);
    }
}

/// A screen whose titles are paragraphs.
fn draw_long_titles(suite: &mut Suite, module: Module, scenes: [Scene; 2]) {
    for scene in scenes {
        let mut app = Opened::new(scene, demo::gateway_in_long_words(), Language::English);
        app.show(module);
        suite.check_stage(&format!("{module:?}-long-titles").to_lowercase(), &mut app.stage);
    }
}

struct Opened {
    stage: Stage,
    hub: Entity<Hub>,
    _dir: tempfile::TempDir,
}

impl Opened {
    fn new(scene: Scene, gateway: forjen_desktop_core::gateway::Recording, language: Language) -> Self {
        let dir = tempfile::tempdir().expect("a folder for the settings");
        let dark = scene.settings.color_mode == ColorMode::Dark;
        let settings = Settings {
            theme: if dark { ThemeChoice::Dark } else { ThemeChoice::Light },
            look: match scene.settings.language {
                VisualLanguage::LiquidGlass => Look::LiquidGlass,
                VisualLanguage::Professional => Look::Professional,
                VisualLanguage::MaterialExpressive => Look::MaterialExpressive,
                VisualLanguage::Minimal => Look::Minimal,
            },
            language,
            ..demo::settings()
        };
        settings.save(dir.path()).expect("the settings are saved");
        let path = dir.path().to_path_buf();
        let kept = std::rc::Rc::new(std::cell::RefCell::new(None));
        let out = kept.clone();
        let stage = Stage::open(scene, move |window, cx| {
            // The app binds its keys before its window opens; `Root` hosts its dialogs and notes.
            forjen_desktop::actions::bind_keys(cx);
            let hub = cx.new(|cx| Hub::open(path, Some(Arc::new(gateway)), cx));
            *out.borrow_mut() = Some(hub.clone());
            let shell = cx.new(|cx| Shell::with_hub(hub, Instant::now(), window, cx));
            // Captures see no native glass: the settings' effects would leave holes.
            Prism::update(cx, |s| s.performance_policy = prism_ui::prelude::PerformancePolicy::Performance);
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("the window opens");
        let hub = kept.borrow_mut().take().expect("built");
        Opened { stage, hub, _dir: dir }
    }

    fn hub(&mut self, edit: impl FnOnce(&mut Hub, &mut gpui_kit::Context<Hub>)) {
        let hub = self.hub.clone();
        self.stage.update(|_, cx: &mut App| hub.update(cx, edit)).expect("the window is open");
    }

    fn show(&mut self, module: Module) {
        self.stage.update(|window, cx| window.dispatch_action(Box::new(Navigate(module)), cx)).expect("the window is open");
    }

    /// Live is read on a thread of its own, which settling the stage does not wait for.
    fn wait_for(&mut self, id: ElementId) {
        use gpui_kit::test::TestWindowExt as _;
        let began = Instant::now();
        while self.stage.update(|window, _| window.try_find(id.clone()).is_none()).expect("the window is open") {
            assert!(began.elapsed() < Duration::from_secs(30), "{id:?} was not drawn");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn click(&mut self, id: ElementId) {
        use gpui_kit::test::TestWindowExt as _;
        self.stage.update(|window, cx| window.click(id, cx)).expect("the window is open");
    }
}
