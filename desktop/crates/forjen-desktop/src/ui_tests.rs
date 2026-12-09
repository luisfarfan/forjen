//! The whole window, driven like a person would, against answers recorded from a real `forjen` (in a
//! queue of its own, host and paths anonymised): no binary, no network, the same result every time.

use std::sync::Arc;
use std::time::Instant;

use forjen_desktop_core::gateway::{Gateway, Recording};
use forjen_desktop_core::request::{Machine, Request, RunFilter};
use forjen_desktop_core::source::Source;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Context, Entity, TestAppContext, Window, WindowHandle};

use crate::actions::{Module, Navigate};
use crate::hub::Hub;
use crate::shell::Shell;

const RUN: &str = "f6bc4f9b97951993d03ba48a6b90886e";

fn args(request: &Request) -> String {
    request.argv().unwrap().join(" ")
}

/// What a FORJEN 0.3.0 answered, for the requests the first screens make.
fn recorded() -> Recording {
    let history = Request::Runs(Machine::Local, RunFilter { limit: 2000, ..Default::default() });
    Recording::default()
        .answer("--version", 0, "forjen 0.3.0\n")
        .answer("schema", 0, include_str!("../tests/fixtures/schema.txt"))
        .answer(&args(&Request::Snapshot(Machine::Local)), 0, include_str!("../tests/fixtures/snapshot.json"))
        .answer(&args(&history), 0, include_str!("../tests/fixtures/runs.json"))
        .answer(&args(&Request::RunShow(Machine::Local, RUN.into())), 0, include_str!("../tests/fixtures/show.json"))
        .answer(&args(&Request::RunExplain(Machine::Local, RUN.into())), 0, include_str!("../tests/fixtures/explain.json"))
        .answer(
            &args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 256 * 1024, follow: false }),
            0,
            include_str!("../tests/fixtures/logs.json"),
        )
}

struct Opened {
    window: WindowHandle<Root>,
    hub: Entity<Hub>,
    _dir: tempfile::TempDir,
}

fn open(cx: &mut TestAppContext, gateway: Recording) -> Opened {
    open_with(cx, gateway, |_| {})
}

/// Opens the window over a data folder that `seed` prepared first.
fn open_with(cx: &mut TestAppContext, gateway: Recording, seed: impl FnOnce(&std::path::Path)) -> Opened {
    open_shared(cx, Arc::new(gateway), seed)
}

/// Opens the window; the test keeps `gateway` to count what was asked of it.
fn open_shared(cx: &mut TestAppContext, gateway: Arc<Recording>, seed: impl FnOnce(&std::path::Path)) -> Opened {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let path = dir.path().to_path_buf();
    let gateway: Arc<dyn Gateway> = gateway;
    let mut hub = None;
    // Tall enough that every card of a screen is on it: what a person reaches by scrolling.
    let window = cx.open_window(gpui_kit::size(gpui_kit::px(1320.), gpui_kit::px(2600.)), |window: &mut Window, cx: &mut Context<Root>| {
        let h = cx.new(|cx| Hub::open(path, Some(gateway), cx));
        hub = Some(h.clone());
        let shell = cx.new(|cx| Shell::with_hub(h, Instant::now(), window, cx));
        Root::new(shell, window, cx)
    });
    cx.run_until_parked();
    Opened { window, hub: hub.expect("built"), _dir: dir }
}

fn navigate(cx: &mut TestAppContext, o: &Opened, module: Module) {
    cx.update_window(o.window.into(), |_, window, cx| window.dispatch_action(Box::new(Navigate(module)), cx)).unwrap();
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx)).unwrap();
}

#[gpui_kit::test]
fn the_keys_bind(cx: &mut TestAppContext) {
    // A keystroke GPUI cannot parse panics when bound: this is where it would.
    cx.update(crate::actions::bind_keys);
}

#[gpui_kit::test]
fn every_screen_draws_from_what_forjen_answered(cx: &mut TestAppContext) {
    let o = open(cx, recorded());
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.caps.value().map(|c| c.version.as_str()), Some("0.3.0"));
        assert!(matches!(hub.snapshots.get(&Machine::Local), Some(Source::Ready(_))), "the snapshot was read");
    });
    for module in Module::ALL {
        navigate(cx, &o, module);
        o.hub.read_with(cx, |hub, _| assert_eq!(hub.module, module));
    }
    o.hub.read_with(cx, |hub, _| {
        let history = &hub.histories[&Machine::Local];
        assert_eq!(history.history.len(), 2, "both recorded runs were read");
    });
}

#[gpui_kit::test]
fn a_run_opens_with_its_detail_and_explanation(cx: &mut TestAppContext) {
    let o = open(cx, recorded());
    navigate(cx, &o, Module::Executions);
    o.hub.update(cx, |hub, cx| hub.select_run(Machine::Local, RUN.into(), cx));
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    o.hub.read_with(cx, |hub, _| {
        let focus = hub.focus.as_ref().expect("a run is open");
        let detail = focus.detail.value().expect("its detail was read");
        assert_eq!(detail.run.label, "lint");
        assert!(focus.explanation.value().is_some(), "and why it ended so");
    });
}

#[gpui_kit::test]
fn a_forjen_that_does_not_answer_is_said_not_hidden(cx: &mut TestAppContext) {
    let o = open(cx, Recording::default());
    for module in Module::ALL {
        navigate(cx, &o, module);
    }
    o.hub.read_with(cx, |hub, _| {
        assert!(hub.caps.value().is_none());
        assert!(hub.caps.problem().is_some(), "the refusal is kept to be shown");
        assert!(!matches!(hub.snapshots.get(&Machine::Local), Some(Source::Ready(_))), "nothing is made up");
    });
}

fn click(cx: &mut TestAppContext, o: &Opened, id: &'static str) {
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn dialog_open(cx: &mut TestAppContext, o: &Opened) -> bool {
    use gpui_kit::component::WindowExt as _;
    cx.update_window(o.window.into(), |_, window, cx| window.has_active_dialog(cx)).unwrap()
}

#[gpui_kit::test]
fn nothing_is_sent_until_the_person_confirms(cx: &mut TestAppContext) {
    let o = open(cx, recorded());
    navigate(cx, &o, Module::Machines);
    let records = |cx: &mut TestAppContext| o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().len());

    click(cx, &o, "pause-local");
    assert!(dialog_open(cx, &o), "the pause is shown before anything is sent");
    assert_eq!(records(cx), 0);
    click(cx, &o, "cancel");
    assert!(!dialog_open(cx, &o));
    assert_eq!(records(cx), 0, "cancelling leaves no trace and sends nothing");

    click(cx, &o, "pause-local");
    click(cx, &o, "confirm");
    let phases: Vec<String> = o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().into_iter().map(|e| e.phase).collect());
    // The recording does not know this operation id, so FORJEN's refusal comes back: recorded too.
    assert_eq!(phases.first().map(String::as_str), Some("confirmed"), "the record is written before the request is sent");
    assert_eq!(phases.len(), 2, "and what FORJEN answered after it: {phases:?}");
}

#[gpui_kit::test]
fn an_operation_left_without_an_answer_is_sent_again_only_once_confirmed(cx: &mut TestAppContext) {
    use forjen_desktop_core::audit::Audit;
    use forjen_desktop_core::ops::plan_for_queue;
    use forjen_desktop_core::request::Action;

    let plan = plan_for_queue(&Machine::Local, Action::Pause, Some(30)).unwrap();
    let id = plan.id.as_str().to_owned();
    let o = open_with(cx, recorded(), |dir| Audit::new(dir).confirmed(&plan).unwrap());
    navigate(cx, &o, Module::Settings);
    let phases =
        |cx: &mut TestAppContext| -> Vec<String> { o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().into_iter().map(|e| e.phase).collect()) };
    assert_eq!(o.hub.read_with(cx, |hub, _| hub.ops.unanswered().len()), 1);

    let button: &'static str = Box::leak(format!("resend-{id}").into_boxed_str());
    click(cx, &o, button);
    assert!(dialog_open(cx, &o), "sending again is confirmed like any operation");
    assert_eq!(phases(cx), ["confirmed"], "nothing is sent or recorded before the confirmation");

    click(cx, &o, "confirm");
    let after = phases(cx);
    assert_eq!(after[..2], ["confirmed", "confirmed"], "recorded again before it is sent: {after:?}");
    assert_eq!(after.len(), 3, "and FORJEN's answer after it: {after:?}");
    o.hub.read_with(cx, |hub, _| {
        let entries = hub.ops.audit.entries();
        assert!(entries.iter().all(|e| e.id == id), "under the same id, so the queue applies it at most once");
        assert!(hub.ops.unanswered().is_empty(), "a refusal is an answer: not offered again");
    });
}

#[gpui_kit::test]
fn a_live_log_is_followed_once_and_not_restarted_when_it_ends(cx: &mut TestAppContext) {
    let follow = args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 0, follow: true });
    let running = include_str!("../tests/fixtures/show.json").replacen("\"state\": \"failed\"", "\"state\": \"running\"", 1);
    let gateway = Arc::new(recorded().answer(&args(&Request::RunShow(Machine::Local, RUN.into())), 0, &running).answer(
        &follow,
        0,
        "{\"ms\":1,\"stream\":\"stdout\",\"text\":\"line 1\"}\nnot json\n",
    ));
    let o = open_shared(cx, gateway.clone(), |_| {});
    navigate(cx, &o, Module::Executions);
    o.hub.update(cx, |hub, cx| hub.select_run(Machine::Local, RUN.into(), cx));
    for _ in 0..5 {
        cx.run_until_parked();
        cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    }
    assert_eq!(gateway.asked(&follow), 1, "followed once; when the follow ended it was not started again");
    o.hub.read_with(cx, |hub, _| {
        let focus = hub.focus.as_ref().expect("open");
        let texts: Vec<&str> = focus.log.iter().map(|r| r.text.as_str()).collect();
        assert!(texts.ends_with(&["line 1", "not json"]), "after the tail, and a line that is not a record is kept: {texts:?}");
        assert!(!focus.wants_follow(&hub.reader));
    });
}
