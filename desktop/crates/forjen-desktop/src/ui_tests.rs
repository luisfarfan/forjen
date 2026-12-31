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

mod live;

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
            &args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 256 * 1024, follow: false, after: None }),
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
    // English whatever the machine speaks: a test changes the language itself.
    forjen_desktop_core::i18n::isolate();
    cx.update(|cx| {
        prism_ui::init(prism_ui::PrismSettings::default(), cx);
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

fn click(cx: &mut TestAppContext, o: &Opened, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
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
    let o = open_with(cx, recorded(), |dir| Audit::new(dir).confirmed(&plan, false).unwrap());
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

/// Lets the timers of the window run (a reconnection waits before it starts again).
fn wait(cx: &mut TestAppContext, o: &Opened, seconds: u64) {
    for _ in 0..seconds * 2 {
        cx.executor().advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    }
}

#[gpui_kit::test]
fn a_live_log_that_drops_is_resumed_without_a_line_repeated_and_stops_when_the_run_ends(cx: &mut TestAppContext) {
    // FORJEN 0.3.0 gives no positions: the follow reads from the beginning, and a reconnection skips what
    // was already received.
    let follow = args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 0, follow: true, after: None });
    let running = include_str!("../tests/fixtures/show.json").replacen("\"state\": \"failed\"", "\"state\": \"running\"", 1);
    let gateway = Arc::new(recorded().answer(&args(&Request::RunShow(Machine::Local, RUN.into())), 0, &running).answer(
        &follow,
        0,
        "{\"ms\":1,\"stream\":\"stdout\",\"text\":\"line 1\"}\nnot json\n",
    ));
    let o = open_shared(cx, gateway.clone(), |_| {});
    navigate(cx, &o, Module::Executions);
    o.hub.update(cx, |hub, cx| hub.select_run(Machine::Local, RUN.into(), cx));
    cx.run_until_parked();
    assert_eq!(gateway.asked(&follow), 1, "followed once the tail was in");
    // The recording ends the follow while the run is still open: it is a dropped connection.
    wait(cx, &o, 4);
    assert!(gateway.asked(&follow) >= 2, "a follow that drops while the run is open is started again");
    o.hub.read_with(cx, |hub, _| {
        let focus = hub.focus.as_ref().expect("open");
        let texts: Vec<&str> = focus.log.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["line 1", "not json"], "read from the beginning, each line once, a line that is not a record kept");
    });
}

#[gpui_kit::test]
fn a_followed_log_resumes_after_its_last_position(cx: &mut TestAppContext) {
    let tail = args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 256 * 1024, follow: false, after: None });
    let follow = args(&Request::RunLogs { machine: Machine::Local, run: RUN.into(), tail: 0, follow: true, after: Some(2) });
    let running = include_str!("../tests/fixtures/show.json").replacen("\"state\": \"failed\"", "\"state\": \"running\"", 1);
    let gateway = Arc::new(
        recorded_041()
            .answer(&args(&Request::RunShow(Machine::Local, RUN.into())), 0, &running)
            .answer(&tail, 0, "{\"seq\":1,\"ms\":1,\"stream\":\"out\",\"text\":\"a\"}\n{\"seq\":2,\"ms\":2,\"stream\":\"out\",\"text\":\"b\"}\n")
            // The follow repeats the last record it was asked to start after, then goes on.
            .answer(&follow, 0, "{\"seq\":2,\"ms\":2,\"stream\":\"out\",\"text\":\"b\"}\n{\"seq\":3,\"ms\":3,\"stream\":\"err\",\"text\":\"c\"}\n"),
    );
    let o = open_shared(cx, gateway.clone(), |_| {});
    navigate(cx, &o, Module::Executions);
    o.hub.update(cx, |hub, cx| hub.select_run(Machine::Local, RUN.into(), cx));
    wait(cx, &o, 1);
    assert_eq!(gateway.asked(&follow), 1, "the follow starts after the tail's last position");
    o.hub.read_with(cx, |hub, _| {
        let focus = hub.focus.as_ref().expect("open");
        assert!(focus.offsets);
        let texts: Vec<&str> = focus.log.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["a", "b", "c"]);
        assert_eq!((focus.last_seq, focus.duplicates_dropped), (Some(3), 1));
    });
}

/// What a FORJEN 0.4.1 answers: its index names the features, and its list gives a cursor.
fn recorded_041() -> Recording {
    let features = r#"{"schema":1,"forjen":"0.4.1","features":["runs-list-cursor","runs-logs-after","snapshot-remotes"]}"#;
    let mut runs: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/runs.json")).unwrap();
    runs["next"] = serde_json::json!("41dac6319cd46e54.b9500013");
    let first = Request::Runs(Machine::Local, RunFilter { limit: 2000, ..Default::default() });
    let older = Request::Runs(Machine::Local, RunFilter { limit: 2000, cursor: Some("41dac6319cd46e54.b9500013".into()), ..Default::default() });
    let page = r#"{"schema":1,"runs":[{"id":"00aa00aa00aa00aa00aa00aa00aa00aa","kind":"supervised","origin":"demo-host","state":"passed","label":"old","requested":1.0}]}"#;
    let schemas = format!("{}pack-catalog\npack-history\ndoctor-report\nfeature-list\n", include_str!("../tests/fixtures/schema.txt"));
    Recording::default()
        .answer("--version", 0, "forjen 0.4.1\n")
        .answer("schema", 0, &schemas)
        .answer("schema --features", 0, features)
        .answer(&args(&Request::Snapshot(Machine::Local)), 0, include_str!("../tests/fixtures/snapshot.json"))
        .answer(&args(&first), 0, &runs.to_string())
        .answer(&args(&older), 0, page)
        .answer(&args(&Request::RunShow(Machine::Local, RUN.into())), 0, include_str!("../tests/fixtures/show.json"))
        .answer(&args(&Request::RunExplain(Machine::Local, RUN.into())), 0, include_str!("../tests/fixtures/explain.json"))
}

#[gpui_kit::test]
fn older_runs_are_read_by_cursor_and_appended_once(cx: &mut TestAppContext) {
    let o = open(cx, recorded_041());
    navigate(cx, &o, Module::Executions);
    o.hub.read_with(cx, |hub, _| {
        let h = &hub.histories[&Machine::Local];
        assert!(h.cursors && h.next.is_some(), "the first page names the next one");
        assert_eq!(h.history.len(), 2);
    });
    o.hub.update(cx, |hub, cx| hub.histories.load_more(&Machine::Local, &mut hub.reader, cx));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| {
        let h = &hub.histories[&Machine::Local];
        assert_eq!(h.history.len(), 3, "the older page follows the first");
        assert!(h.complete && h.next.is_none(), "a page without a next is the last");
        assert_eq!(h.history.runs().last().map(|r| r.label.as_str()), Some("old"));
    });
}

#[gpui_kit::test]
fn a_cancel_needs_its_acknowledgement_before_anything_is_recorded_or_sent(cx: &mut TestAppContext) {
    use forjen_desktop_core::model::run::Run;
    let o = open(cx, recorded());
    let run: Run =
        serde_json::from_str(r#"{"id":"0123456789abcdef0123456789abcdef","kind":"supervised","origin":"demo-host","state":"running","label":"t"}"#)
            .unwrap();
    let plan =
        forjen_desktop_core::ops::plan_for_run(&Machine::Local, &run, Some("demo-host"), forjen_desktop_core::request::Action::Cancel, None).unwrap();
    let hub = o.hub.clone();
    cx.update_window(o.window.into(), |_, window, cx| crate::confirm::ask(&hub, plan, window, cx)).unwrap();
    cx.run_until_parked();
    click(cx, &o, "confirm");
    assert!(dialog_open(cx, &o), "the button does nothing until the person ticks that it cannot be undone");
    assert!(o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().is_empty()), "nothing recorded, nothing sent");
    click(cx, &o, "acknowledge");
    click(cx, &o, "confirm");
    assert!(!dialog_open(cx, &o));
    let first = o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().into_iter().next()).expect("recorded");
    assert_eq!((first.phase.as_str(), first.risk.as_str(), first.acknowledged), ("confirmed", "high", true));
}

#[gpui_kit::test]
fn an_unanswered_operation_found_in_the_queue_s_record_is_answered_from_it(cx: &mut TestAppContext) {
    use forjen_desktop_core::audit::Audit;
    use forjen_desktop_core::ops::{plan_for_queue, plan_gate};
    use forjen_desktop_core::request::Action;
    let pause = plan_for_queue(&Machine::Local, Action::Pause, Some(30)).unwrap();
    let gate = plan_gate(std::path::Path::new("/w/app"));
    let mut snapshot: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/snapshot.json")).unwrap();
    snapshot["operations"] = serde_json::json!([{"id": pause.id.as_str(), "action": "pause", "state": "applied", "requested": 1.0}]);
    let gateway = recorded().answer(&args(&Request::Snapshot(Machine::Local)), 0, &snapshot.to_string());
    let (p, g) = (pause.clone(), gate.clone());
    let o = open_with(cx, gateway, move |dir| {
        let audit = Audit::new(dir);
        audit.confirmed(&p, false).unwrap();
        audit.confirmed(&g, false).unwrap();
    });
    o.hub.read_with(cx, |hub, _| {
        assert!(hub.ops.unanswered().is_empty(), "nothing is left for the person to resend");
        assert_eq!(hub.ops.recovered.reconciled.len(), 1, "the pause was found in the queue's record");
        assert_eq!(hub.ops.recovered.interrupted.len(), 1, "the gate was interrupted: said, never sent again by itself");
        let entries = hub.ops.audit.entries();
        assert!(entries.iter().any(|e| e.id == pause.id.as_str() && e.phase == "answered" && e.state == "applied"));
    });
}

#[gpui_kit::test]
fn an_older_snapshot_arriving_late_never_replaces_a_newer_one(cx: &mut TestAppContext) {
    use forjen_desktop_core::model::snapshot::Snapshot;
    let o = open(cx, recorded());
    let shown = o.hub.read_with(cx, |hub, _| hub.snapshots[&Machine::Local].value().cloned()).expect("read");
    let mut older: Snapshot = shown.clone();
    older.captured -= 60.0;
    older.role = "stale".into();
    o.hub.update(cx, |hub, _| hub.snapshot_arrived(&Machine::Local, Ok(older)));
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.snapshots[&Machine::Local].value().map(|s| s.role.clone()), Some(shown.role.clone())));
    let mut newer = shown;
    newer.captured += 60.0;
    newer.role = "fresh".into();
    o.hub.update(cx, |hub, _| hub.snapshot_arrived(&Machine::Local, Ok(newer)));
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.snapshots[&Machine::Local].value().map(|s| s.role.as_str()), Some("fresh")));
}

/// What a FORJEN 0.4.1 with the lab answers: a pack with one skill, two proposals (one to evaluate, one
/// waiting for its review), and empty reports.
fn recorded_lab() -> Recording {
    use forjen_desktop_core::request::Request as R;
    let schemas = format!(
        "{}pack-catalog\npack-history\ndoctor-report\nfeature-list\nlab-report\nperf-report\nlab-proposal-list\nlab-opportunities\nlab-proposal\n",
        include_str!("../tests/fixtures/schema.txt")
    );
    let catalog = r#"{"schema":1,"packs":[{"name":"core","version":"0.1.0","origin":"embedded","valid":true},{"name":"house","version":"1.1.0","origin":"local","owner":"platform","valid":true,"skills":["api"]}]}"#;
    let proposals = r#"{"schema":1,"proposals":[
        {"id":"p-draft","pack":"house","kind":"modify","state":"draft","summary":"Say what each error means","skills":["api"],"author":{"kind":"agent","name":"claude"},"files":[{"path":"skills/api/SKILL.md"}]},
        {"id":"p-eval","pack":"house","kind":"create","state":"evaluated","summary":"A skill for the db","skills":["db"],"author":{"kind":"agent","name":"codex"},"files":[{"path":"skills/db/SKILL.md"}]}]}"#;
    let opportunities = r#"{"schema":1,"pack":"house","opportunities":[{"kind":"modify","summary":"api errors keep being asked","skills":["api"],"support":4,"basis":"association"}]}"#;
    let history = r#"{"schema":1,"name":"house","installed":{"version":"1.1.0","sha256":"bb"},"entries":[{"at":"2026-12-01","version":"1.0.0","sha256":"aa","event":"added","restorable":true},{"at":"2026-12-02","version":"1.1.0","sha256":"bb","event":"added","restorable":true}]}"#;
    let empty_report = r#"{"schema":1,"forjen":"0.4.1","from":0,"to":1}"#;
    recorded_041()
        .answer("schema", 0, &schemas)
        .answer(&args(&R::PackCatalog), 0, catalog)
        .answer(&args(&R::LabProposals), 0, proposals)
        .answer(&args(&R::LabOpportunities { since_days: 30, pack: "house".into() }), 0, opportunities)
        .answer(&args(&R::PackHistory("house".into())), 0, history)
        .answer(&args(&R::LabAnalyze { since_days: 30 }), 0, empty_report)
        .answer(&args(&R::LabPerf { since_days: 30 }), 0, empty_report)
}

#[gpui_kit::test]
fn the_lab_screens_draw_and_a_review_is_never_a_button(cx: &mut TestAppContext) {
    let gateway = Arc::new(recorded_lab());
    let o = open_shared(cx, gateway.clone(), |_| {});
    for module in [Module::Skills, Module::Governance, Module::Evolution, Module::Performance] {
        navigate(cx, &o, module);
    }
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.lab.packs.value().map(|c| c.packs.len()), Some(2));
        assert_eq!(hub.lab.opportunity_pack().as_deref(), Some("house"), "the first pack with skills");
        assert_eq!(hub.lab.opportunities.value().map(|o| o.opportunities.len()), Some(1), "looked for once the catalogue was known");
        assert_eq!(hub.lab.proposals.value().map(Vec::len), Some(2));
    });
    // The evaluated proposal waits for a person: there is no button that reviews or approves it.
    navigate(cx, &o, Module::Evolution);
    assert!(has(cx, &o, "evaluate-p-draft"), "a draft is evaluated from here, after confirmation");
    assert!(
        !has(cx, &o, "publish-p-eval") && !has(cx, &o, "review-p-eval") && !has(cx, &o, "approve-p-eval"),
        "nothing here reviews or publishes it"
    );
    assert!(has(cx, &o, "terminal-p-eval"), "the review is handed to a terminal");

    click(cx, &o, "evaluate-p-draft");
    assert!(dialog_open(cx, &o), "evaluating starts work: it is confirmed first");
    click(cx, &o, "cancel");
    assert!(o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().is_empty()));

    // A rollback is offered only to a version kept whole and not installed.
    o.hub.update(cx, |hub, cx| hub.select_pack("house".into(), cx));
    navigate(cx, &o, Module::Governance);
    assert!(has(cx, &o, "rollback-house-1.0.0"));
    assert!(!has(cx, &o, "rollback-house-1.1.0"), "the installed version is not offered");
}

#[gpui_kit::test]
fn an_organization_s_packs_are_read_as_it_and_rolled_back_only_at_a_terminal(cx: &mut TestAppContext) {
    use forjen_desktop_core::request::Request as R;
    // Pack names are in the organization's namespace: asked without it, FORJEN answers with other names
    // ("engineering" where acme calls it "house") and refuses the opportunities of a name it lacks.
    let catalog = r#"{"schema":1,"packs":[{"name":"house","version":"1.1.0","origin":"local","valid":true,"skills":["api"]}]}"#;
    let history = r#"{"schema":1,"name":"house","installed":{"version":"1.1.0","sha256":"bb"},"entries":[{"at":"2026-12-01","version":"1.0.0","sha256":"aa","event":"added","restorable":true},{"at":"2026-12-02","version":"1.1.0","sha256":"bb","event":"added","restorable":true}]}"#;
    let gateway = Arc::new(recorded_lab().answer(&for_org("acme", R::PackCatalog), 0, catalog).answer(
        &for_org("acme", R::PackHistory("house".into())),
        0,
        history,
    ));
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Skills);
    assert_eq!(gateway.asked(&for_org("acme", R::PackCatalog)), 1, "the catalogue is read as acme");
    assert_eq!(gateway.asked(&args(&R::PackCatalog)), 0, "never as no organization while one is chosen");

    o.hub.update(cx, |hub, cx| hub.select_pack("house".into(), cx));
    cx.run_until_parked();
    assert_eq!(gateway.asked(&for_org("acme", R::PackHistory("house".into()))), 1);
    navigate(cx, &o, Module::Governance);
    // A change is never made as an organization: the rollback is the person's, at a terminal.
    assert!(!has(cx, &o, "rollback-house-1.0.0"), "no button rolls back an organization's pack");
}

#[gpui_kit::test]
fn a_repository_screen_opens_one_for_the_person_unless_they_are_choosing(cx: &mut TestAppContext) {
    use forjen_desktop_core::settings::Settings;
    let project = std::sync::Mutex::new(None::<std::path::PathBuf>);
    let o = open_shared(cx, Arc::new(recorded_flow()), |dir| {
        let demo = dir.join("demo");
        std::fs::create_dir(&demo).unwrap();
        Settings { projects: vec![demo.clone()], ..Default::default() }.save(dir).unwrap();
        *project.lock().unwrap() = Some(demo);
    });
    let demo = project.into_inner().unwrap().unwrap();
    // The Overview is not a repository's screen: nothing is opened there.
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.selected_project, None));

    navigate(cx, &o, Module::Delivery);
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.selected_project.as_ref(), Some(&demo), "Delivery opens a repository instead of asking for one");
        assert!(hub.project_reason.as_deref().is_some_and(|r| r.starts_with("demo: ")), "{:?}", hub.project_reason);
    });

    // The person asks for the list: nothing is opened for them while they choose, on any screen.
    o.hub.update(cx, |hub, cx| {
        hub.selected_project = None;
        hub.project_reason = None;
        hub.choosing_project = true;
        cx.notify();
    });
    navigate(cx, &o, Module::Pipelines);
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.selected_project, None, "choosing is the person's"));

    // What they choose is theirs: no reason is shown for it.
    o.hub.update(cx, |hub, _| crate::hub::choose_project(hub, demo.clone()));
    o.hub.read_with(cx, |hub, _| assert!(hub.project_reason.is_none() && !hub.choosing_project));
}

/// A project the recorded documents describe (no such directory is read: the answers are recorded).
const DEMO: &str = "/work/demo-api";

/// What a FORJEN 0.7.1 answers for Flow, Delivery and Pipelines. The flow is made up (no real records);
/// the velocity and the pipeline map are what the real binary wrote for a demo repository.
fn recorded_flow() -> Recording {
    use forjen_desktop_core::request::Request as R;
    let schemas = format!("{}feature-list\nlab-report\nflow-report\nvelocity-report\npipeline-map\n", include_str!("../tests/fixtures/schema.txt"));
    recorded_041()
        .answer("schema", 0, &schemas)
        .answer(&args(&R::LabFlow { since_days: 30 }), 0, include_str!("../tests/fixtures/flow.json"))
        .answer(&args(&R::LabVelocity { repo: DEMO.into(), since_days: 30 }), 0, include_str!("../tests/fixtures/velocity.json"))
        .answer(&args(&R::PipelineDiscover { repo: DEMO.into() }), 0, include_str!("../tests/fixtures/pipeline.json"))
}

fn has(cx: &mut TestAppContext, o: &Opened, id: &str) -> bool {
    let id = gpui_kit::SharedString::from(id.to_owned());
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id.clone()).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn flow_delivery_and_pipelines_show_what_forjen_measured_and_what_it_did_not(cx: &mut TestAppContext) {
    use forjen_desktop_core::request::Request as R;
    let gateway = Arc::new(recorded_flow());
    let o = open_shared(cx, gateway.clone(), |_| {});
    let (velocity, pipelines) = (args(&R::LabVelocity { repo: DEMO.into(), since_days: 30 }), args(&R::PipelineDiscover { repo: DEMO.into() }));
    navigate(cx, &o, Module::Flow);
    navigate(cx, &o, Module::Delivery);
    navigate(cx, &o, Module::Pipelines);
    assert_eq!((gateway.asked(&velocity), gateway.asked(&pipelines)), (0, 0), "read per project: nothing before one is open");

    o.hub.update(cx, |hub, _| hub.selected_project = Some(DEMO.into()));
    navigate(cx, &o, Module::Delivery);
    assert!(has(cx, &o, "d-read"), "Delivery drew the project open");
    navigate(cx, &o, Module::Pipelines);
    assert!(has(cx, &o, "p-read"), "Pipelines drew the project open");
    navigate(cx, &o, Module::Delivery);
    assert_eq!((gateway.asked(&velocity), gateway.asked(&pipelines)), (1, 1), "each read once, not on every visit");
    click(cx, &o, "d-read");
    cx.run_until_parked();
    assert_eq!(gateway.asked(&velocity), 2, "and again when asked");

    o.hub.read_with(cx, |hub, _| {
        let flow = hub.lab.flow.value().expect("the flow was read");
        assert_eq!((flow.totals.executions, flow.totals.supervised), (15, 40), "gates and supervised runs, apart");
        let repo = hub.repos.get(std::path::Path::new(DEMO)).expect("the project was read");
        let measures = &repo.velocity.value().expect("its delivery").measures;
        let recovery = measures.iter().find(|m| m.name == "recovery-time").expect("listed");
        assert_eq!(forjen_desktop_core::delivery::figure(recovery), None, "absent stays absent, with its reason: {}", recovery.basis);
        let lead = measures.iter().find(|m| m.name == "lead-time").expect("listed");
        assert_eq!(forjen_desktop_core::delivery::figure(lead).as_deref(), Some("48 hours"), "a measured one is shown");
        let map = repo.pipelines.value().expect("its pipelines");
        assert_eq!((map.repos[0].summary.jobs, map.repos[0].summary.unknown), (3, 2));
    });
    navigate(cx, &o, Module::Flow);
    assert!(has(cx, &o, "flow-read"), "Flow drew its report");
}

#[gpui_kit::test]
fn a_forjen_before_060_says_flow_is_not_offered(cx: &mut TestAppContext) {
    let o = open(cx, recorded_lab());
    navigate(cx, &o, Module::Flow);
    o.hub.read_with(cx, |hub, _| {
        let problem = hub.lab.flow.problem().expect("said, not hidden");
        assert!(matches!(problem, forjen_desktop_core::source::Problem::Unsupported { .. }), "{problem:?}");
        assert!(problem.message().contains("0.6.0"), "{}", problem.message());
    });
}

/// Two organizations, each with its harness root; acme also with its experiments folder.
fn seed_orgs(dir: &std::path::Path) {
    use forjen_desktop_core::settings::{OrgEntry, Settings};
    let acme = OrgEntry { name: "acme".into(), harness: Some("/work/acme-harness".into()), experiments: Some("/work/acme/experiments".into()) };
    let beta = OrgEntry { name: "beta".into(), harness: Some("/work/beta-harness".into()), experiments: None };
    Settings { organizations: vec![acme, beta], ..Default::default() }.save(dir).unwrap();
}

/// A request made for `org`, as the recording knows it.
fn for_org(org: &str, request: Request) -> String {
    let org = forjen_desktop_core::request::Org::new(org).unwrap();
    forjen_desktop_core::gateway::recorded_as(&Request::InOrg { org, request: Box::new(request) }).unwrap()
}

/// What a FORJEN with the organization's documents answers: the harness status as the real 0.7.1 wrote it
/// (anonymised, varied by hand), bottlenecks and experiments from their schemas, for acme; beta's status
/// says it is beta's.
fn recorded_org(offers_bottlenecks: bool) -> Recording {
    use forjen_desktop_core::request::Request as R;
    let extra = if offers_bottlenecks { "bottleneck-report\nperf-experiment-list\n" } else { "" };
    let schemas = format!("{}feature-list\nharness-report\nharness-discovery\n{extra}", include_str!("../tests/fixtures/schema.txt"));
    let beta = include_str!("../tests/fixtures/harness-status.json").replace("\"org\": \"acme\"", "\"org\": \"beta\"");
    let experiments = Some("/work/acme/experiments".into());
    recorded_041()
        .answer("schema", 0, &schemas)
        .answer(&for_org("acme", R::HarnessStatus { root: "/work/acme-harness".into() }), 0, include_str!("../tests/fixtures/harness-status.json"))
        .answer(&for_org("beta", R::HarnessStatus { root: "/work/beta-harness".into() }), 0, &beta)
        .answer(&for_org("acme", R::LabBottlenecks { since_days: 30, experiments }), 0, include_str!("../tests/fixtures/bottlenecks.json"))
        .answer(&for_org("acme", R::LabExperiments { dir: "/work/acme/experiments".into() }), 126, include_str!("../tests/fixtures/experiments.json"))
}

/// Opens the screen of an organization's view (Harness, Bottlenecks, Experiments).
fn show(cx: &mut TestAppContext, o: &Opened, view: forjen_desktop_core::org::OrgView) {
    use forjen_desktop_core::org::OrgView;
    let module = match view {
        OrgView::Harness => Module::Organization,
        OrgView::Bottlenecks => Module::Bottlenecks,
        OrgView::Experiments => Module::Experiments,
    };
    navigate(cx, o, module);
}

#[gpui_kit::test]
fn an_organization_is_read_on_demand_and_never_shows_another_s_answers(cx: &mut TestAppContext) {
    use forjen_desktop_core::org::OrgView;
    use forjen_desktop_core::request::Request as R;
    let gateway = Arc::new(recorded_org(true));
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    let acme_status = for_org("acme", R::HarnessStatus { root: "/work/acme-harness".into() });
    let ranked = for_org("acme", R::LabBottlenecks { since_days: 30, experiments: Some("/work/acme/experiments".into()) });
    // The Overview, the first screen, answers from the organization's cheap documents: status and bottlenecks.
    assert_eq!((gateway.asked(&acme_status), gateway.asked(&ranked)), (1, 1), "the Overview reads them once");

    navigate(cx, &o, Module::Organization);
    assert!(has(cx, &o, "org-read") && has(cx, &o, "org-plan"), "the harness drew");
    assert_eq!(gateway.asked(&acme_status), 1, "not read again on the Standard page");
    o.hub.read_with(cx, |hub, _| {
        let status = hub.org.docs.status.value().expect("acme's status");
        assert_eq!(status.org, "acme");
        assert!(hub.org.docs.plan.value().is_none() && hub.org.docs.discovery.value().is_none(), "the costly reads wait to be asked");
    });

    show(cx, &o, OrgView::Bottlenecks);
    let first_run = "run-slow:api:test-dd88ddc79034b87836c8c22382a749e2";
    assert!(has(cx, &o, first_run), "FORJEN's first bottleneck is drawn, its runs offered to open");
    o.hub.read_with(cx, |hub, _| {
        let ids: Vec<String> = hub.org.docs.bottlenecks.value().expect("ranked").bottlenecks.iter().map(|b| b.id.clone()).collect();
        assert_eq!(ids, ["slow:api:test", "flaky:web:e2e", "repeated:api:lint"], "in FORJEN's order");
    });
    show(cx, &o, OrgView::Experiments);
    assert!(has(cx, &o, "run-api-test-shards.toml-dd88ddc79034b87836c8c22382a749e2"), "the experiments of the folder, with exit 126");
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.org.docs.experiments.value().map(|l| l.problems.len()), Some(1)));

    // A run of the evidence opens in Executions (its detail, from the local history).
    click(cx, &o, "run-api-test-shards.toml-dd88ddc79034b87836c8c22382a749e2");
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.module, Module::Executions);
        assert!(hub.focus.as_ref().is_some_and(|f| f.is(&Machine::Local, "dd88ddc79034b87836c8c22382a749e2")));
    });
    o.hub.update(cx, |hub, cx| hub.set_module(Module::Organization, cx));
    cx.run_until_parked();
    show(cx, &o, OrgView::Harness);
    assert_eq!((gateway.asked(&acme_status), gateway.asked(&ranked)), (1, 1), "each read once, not on every visit");

    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "beta", cx));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.org.docs.status.value().map(|s| s.org.as_str()), Some("beta"), "beta's own answer");
        assert!(hub.org.docs.bottlenecks.value().is_none() && hub.org.docs.experiments.value().is_none(), "nothing of acme's is kept");
    });
    show(cx, &o, OrgView::Bottlenecks);
    o.hub.read_with(cx, |hub, _| assert!(hub.org.docs.bottlenecks.value().is_none(), "beta has no recorded bottlenecks: acme's are not shown"));
    assert_eq!(gateway.asked(&ranked), 1, "acme's ranking was not asked for beta");

    click(cx, &o, "org-read");
    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "acme", cx));
    show(cx, &o, OrgView::Harness);
    assert_eq!(gateway.asked(&acme_status), 2, "choosing acme again reads it again");
}

#[gpui_kit::test]
fn certification_is_read_for_the_organization_chosen_and_says_pass_absence_and_blocked_apart(cx: &mut TestAppContext) {
    use forjen_desktop_core::certify::Tally;
    let schemas = format!(
        "{}feature-list\nharness-report\nharness-discovery\nbottleneck-report\nperf-experiment-list\ncertification\n",
        include_str!("../tests/fixtures/schema.txt")
    );
    let record = r#"{"schema":1,"tree":"t1","commit":"c1","base":"b1","checks":[],"forjen":"0.11.1","certified_at":"2026-12-11T01:35:44Z"}"#;
    let recording = recorded_org(true)
        .answer("schema", 0, &schemas)
        .answer("-C /work/api certified --json", 0, record)
        .answer("-C /work/web certified --json", 1, "null\n")
        .answer("-C /work/services/catalog certified --json", 1, "null\n")
        .answer("-C /work/search certified --json", 1, "null\n")
        .refuse("-C /work/billing certified --json", 126, "forjen: not a git repository");
    let gateway = Arc::new(recording);
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Repositories);
    o.hub.read_with(cx, |hub, _| {
        let set = hub.certification.set.value().expect("read for acme");
        assert_eq!(set.org.as_deref(), Some("acme"));
        assert_eq!(set.tally(), Tally { proven: 1, not_on_record: 3, not_judged: 1 }, "absence is not failure, blocked is apart");
    });
    assert_eq!(gateway.asked("-C /work/api certified --json"), 1, "read once, by the Overview or the screen");

    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "beta", cx));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| {
        let set = hub.certification.set.value().expect("read for beta");
        assert_eq!(set.org.as_deref(), Some("beta"), "acme's answer is never shown for beta");
    });
}

#[gpui_kit::test]
fn certification_asks_no_repository_this_machine_lacks_and_stops_when_the_status_cannot_be_read(cx: &mut TestAppContext) {
    use forjen_desktop_core::certify::Tally;
    use forjen_desktop_core::request::Request as R;
    let schemas = format!(
        "{}feature-list\nharness-report\nharness-discovery\nbottleneck-report\nperf-experiment-list\ncertification\n",
        include_str!("../tests/fixtures/schema.txt")
    );
    // Billing is not on this machine: the harness says so, and certification does not ask about it.
    let absent = include_str!("../tests/fixtures/harness-status.json").replace("\"state\": \"unable\"", "\"state\": \"absent\"");
    let status = for_org("acme", R::HarnessStatus { root: "/work/acme-harness".into() });
    let recording = recorded_org(true)
        .answer("schema", 0, &schemas)
        .answer(&status, 0, &absent)
        .answer("-C /work/api certified --json", 1, "null\n")
        .answer("-C /work/web certified --json", 1, "null\n")
        .answer("-C /work/services/catalog certified --json", 1, "null\n")
        .answer("-C /work/search certified --json", 1, "null\n")
        .refuse(&for_org("beta", R::HarnessStatus { root: "/work/beta-harness".into() }), 2, "forjen: no harness.toml here");
    let gateway = Arc::new(recording);
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Repositories);
    o.hub.read_with(cx, |hub, _| {
        let set = hub.certification.set.value().expect("read for acme");
        assert_eq!(set.tally(), Tally { proven: 0, not_on_record: 4, not_judged: 0 }, "an absent clone is not BLOCKED");
    });
    assert_eq!(gateway.asked("-C /work/billing certified --json"), 0, "a repository this machine lacks is not asked");

    // Beta's status is refused: certification says why, and nothing asks the status again by itself.
    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "beta", cx));
    cx.run_until_parked();
    let beta = for_org("beta", R::HarnessStatus { root: "/work/beta-harness".into() });
    let asked = gateway.asked(&beta);
    assert!(asked <= 1, "the status is asked once, not again after each refusal: {asked}");
    o.hub.read_with(cx, |hub, _| {
        assert!(matches!(hub.certification.set, Source::Failed(_)), "the refusal is said, not waited on");
        assert!(!hub.certification.want);
    });
}

#[gpui_kit::test]
fn a_fleet_preview_is_never_applied_to_another_manifest(cx: &mut TestAppContext) {
    let o = open(cx, recorded());
    o.hub.update(cx, |hub, cx| {
        hub.settings.fleet_manifest = Some("/work/a/fleet.toml".into());
        hub.save_settings(cx);
        hub.lab.fleet_plan.settle(Ok(("/work/a/fleet.toml".into(), "would add pack x".into())), std::time::SystemTime::now());
        // The manifest changes in Settings: the preview made of the other one is forgotten.
        hub.settings.fleet_manifest = Some("/work/b/fleet.toml".into());
        hub.save_settings(cx);
        assert!(matches!(hub.lab.fleet_plan, Source::Idle), "a preview of /work/a is not offered for /work/b");
        assert_eq!(crate::state::lab::fleet_manifest(hub).as_deref(), Some(std::path::Path::new("/work/b/fleet.toml")));
    });
}

#[gpui_kit::test]
fn the_menu_holds_the_screens_that_are_not_inside_another(cx: &mut TestAppContext) {
    let o = open(cx, recorded());
    for m in Module::ALL {
        assert_eq!(has(cx, &o, &format!("nav-{m:?}")), m.parent().is_none(), "{m:?}");
    }
}

#[gpui_kit::test]
fn a_repository_chosen_in_the_list_is_told_beside_it_and_its_pages_open_on_it(cx: &mut TestAppContext) {
    let unproven = ["api", "web", "services/catalog", "search"]
        .into_iter()
        .fold(recorded_org(true), |r, repo| r.answer(&format!("-C /work/{repo} certified --json"), 1, "null\n"));
    let o = open_shared(cx, Arc::new(unproven), seed_orgs);
    navigate(cx, &o, Module::Repositories);
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.selected_project, None, "none is opened for the person: the list is the answer"));
    assert!(!has(cx, &o, "repository-panel"));

    // The most serious first: billing, then web.
    click(cx, &o, ("needs", 1usize));
    let web = std::path::PathBuf::from("/work/web");
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.selected_project.as_ref(), Some(&web)));
    assert!(has(cx, &o, "repository-panel") && has(cx, &o, "repository-update"), "with the command that settles it");

    click(cx, &o, "repository-open-Pipelines");
    o.hub.read_with(cx, |hub, _| assert_eq!((hub.module, hub.selected_project.as_ref()), (Module::Pipelines, Some(&web))));
    click(cx, &o, "repository-back");
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.module, Module::Repositories));
    click(cx, &o, "repository-close");
    assert!(!has(cx, &o, "repository-panel"));

    // What needs nothing is one line until it is asked for.
    click(cx, &o, "repositories-all");
    click(cx, &o, ("quiet", 0usize));
    o.hub.read_with(cx, |hub, _| assert_eq!(hub.selected_project.as_deref(), Some(std::path::Path::new("/work/api"))));
}

#[gpui_kit::test]
fn a_workspace_s_checkouts_and_inventory_are_read_only_when_asked(cx: &mut TestAppContext) {
    use forjen_desktop_core::request::Request as R;
    let root = || std::path::PathBuf::from("/work/acme");
    let (checkouts, inventory, tasks) = (
        for_org("acme", R::HarnessCheckouts { root: root() }),
        for_org("acme", R::HarnessInventory { root: root() }),
        for_org("acme", R::HarnessInventoryTasks { root: root() }),
    );
    let schemas = format!(
        "{}feature-list\nharness-report\nharness-discovery\ncheckout-report\ninventory-report\ninventory-tasks\n",
        include_str!("../tests/fixtures/schema.txt")
    );
    let recording = recorded_org(false)
        .answer("schema", 0, &schemas)
        .answer(&checkouts, 0, include_str!("../tests/fixtures/checkouts.json"))
        .answer(&inventory, 126, include_str!("../tests/fixtures/inventory.json"))
        .answer(&tasks, 0, include_str!("../tests/fixtures/inventory-tasks.json"));
    let gateway = Arc::new(recording);
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Organization);
    assert!(has(cx, &o, "org-checkouts") && has(cx, &o, "org-inventory"));
    assert_eq!((gateway.asked(&checkouts), gateway.asked(&inventory), gateway.asked(&tasks)), (0, 0, 0), "nothing read before it is asked");

    o.hub.update(cx, |hub, _| hub.org.choose_workspace(root()));
    click(cx, &o, "org-checkouts");
    click(cx, &o, "org-inventory");
    assert_eq!((gateway.asked(&checkouts), gateway.asked(&inventory), gateway.asked(&tasks)), (1, 1, 1), "one call per document, for acme");
    o.hub.read_with(cx, |hub, _| {
        let report = hub.org.docs.checkouts.value().expect("acme's checkouts");
        assert_eq!(forjen_desktop_core::workspace::checkout_count(&report.repos), 4);
        assert!(hub.org.docs.inventory.value().is_some(), "exit 126 still carries the inventory");
    });
    o.hub.read_with(cx, |hub, _| {
        let (report, tasks) = (hub.org.docs.inventory.value().expect("read"), hub.org.docs.inventory_tasks.value());
        let totals = forjen_desktop_core::workspace::totals(report, tasks);
        assert_eq!((totals.tasks, totals.unknown_tools, totals.suites), (11, 2, 4), "variants grouped by the identities read beside it");
    });

    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "beta", cx));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| assert!(hub.org.docs.inventory.value().is_none() && hub.org.workspace.is_none(), "nothing of acme's is kept"));
}

#[gpui_kit::test]
fn a_forjen_without_bottlenecks_says_so(cx: &mut TestAppContext) {
    use forjen_desktop_core::org::OrgView;
    let o = open_shared(cx, Arc::new(recorded_org(false)), seed_orgs);
    navigate(cx, &o, Module::Organization);
    show(cx, &o, OrgView::Bottlenecks);
    o.hub.read_with(cx, |hub, _| {
        let problem = hub.org.docs.bottlenecks.problem().expect("said, not hidden");
        assert!(matches!(problem, forjen_desktop_core::source::Problem::Unsupported { .. }), "{problem:?}");
    });
    assert!(has(cx, &o, "org-read"), "the screen still draws");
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
