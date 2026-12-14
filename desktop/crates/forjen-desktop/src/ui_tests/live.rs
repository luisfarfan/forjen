//! The live flow: when it is followed, and how a person goes through it.

use super::*;

/// What `lab live --follow` said of acme: a document, then the same with a turn that ended.
fn recorded_live() -> Recording {
    let schemas = format!("{}feature-list\nharness-report\nlive-flow\n", include_str!("../../tests/fixtures/schema.txt"));
    recorded_org(false).answer("schema", 0, &schemas).answer(&live_of("acme"), 0, include_str!("../../tests/fixtures/live.jsonl"))
}

fn live_of(org: &str) -> String {
    for_org(org, Request::LabLive { roots: vec![format!("/work/{org}-harness").into()] })
}

#[gpui_kit::test]
fn the_live_flow_is_followed_only_on_its_screen_and_for_the_organization_chosen(cx: &mut TestAppContext) {
    let gateway = Arc::new(recorded_live());
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    assert_eq!(gateway.asked(&live_of("acme")), 0, "nothing is followed before it is looked at");
    navigate(cx, &o, Module::Live);
    assert!(gateway.asked(&live_of("acme")) >= 1);
    o.hub.read_with(cx, |hub, _| {
        let said: Vec<(&str, usize)> = hub.live.changes.iter().map(|c| (c.id.as_str(), c.commits)).collect();
        assert_eq!(said.first(), Some(&("session:1", 0)), "the turn that ended is said");
        assert_eq!(hub.live.flow.value().map(|f| f.org.as_str()), Some("acme"));
    });
    cx.executor().advance_clock(std::time::Duration::from_secs(600));
    cx.run_until_parked();
    assert_eq!(gateway.asked(&live_of("acme")), 7, "one that keeps ending is started again six times, then said");
    o.hub.read_with(cx, |hub, _| assert!(hub.live.flow.problem().is_some() && hub.live.flow.value().is_some(), "over what was last known"));
    navigate(cx, &o, Module::Overview);
    let asked = gateway.asked(&live_of("acme"));
    cx.executor().advance_clock(std::time::Duration::from_secs(60));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| assert!(!hub.live.following(), "leaving the screen ends it"));
    assert_eq!(gateway.asked(&live_of("acme")), asked, "and nothing starts it again");
    let changes = o.hub.read_with(cx, |hub, _| hub.live.changes.len());
    navigate(cx, &o, Module::Live);
    o.hub.read_with(cx, |hub, _| {
        assert_eq!(hub.live.changes.len(), changes + 1, "what changed while nobody looked is not news: only what was seen to")
    });
    o.hub.update(cx, |hub, cx| crate::state::org::choose(hub, "beta", cx));
    cx.run_until_parked();
    o.hub.read_with(cx, |hub, _| {
        assert!(hub.live.flow.value().is_none() && hub.live.changes.is_empty(), "acme's work is never shown as beta's");
        assert!(hub.live.flow.problem().is_some(), "that beta could not be read is said");
    });
}

#[gpui_kit::test]
fn the_live_flow_is_gone_through_by_level_by_list_and_by_key(cx: &mut TestAppContext) {
    let o = open_with(cx, recorded_live(), seed_orgs);
    navigate(cx, &o, Module::Live);
    assert!(has(cx, &o, "live-canvas") && has(cx, &o, "live-panel"), "the graph and what it comes from");
    click(cx, &o, segment("live-mode", "2"));
    assert!(has(cx, &o, "live-list-rows-1") && !has(cx, &o, "live-canvas"), "the same as text");
    // The first row under the repository is its session: it opens in the panel, with a way to its work.
    click(cx, &o, "live-list-rows-1");
    assert!(has(cx, &o, "live-follow-one"));
    click(cx, &o, "live-follow-one");
    assert!(has(cx, &o, "live-session") && has(cx, &o, "live-repo"), "its level, and the way back");
    click(cx, &o, "live-repo");
    assert!(!has(cx, &o, "live-session"));
    click(cx, &o, segment("live-only", "2"));
    assert!(has(cx, &o, "live-list-rows-2") && !has(cx, &o, "live-list-rows-3"), "the candidate and the check that failed, under their repository");
    click(cx, &o, "live-org");
    click(cx, &o, segment("live-only", "0"));
    click(cx, &o, segment("live-mode", "1"));
    assert!(has(cx, &o, "live-timeline-rows-0"));
    click(cx, &o, segment("live-mode", "0"));
    click(cx, &o, "live-canvas");
    for key in ["right", "enter", "down", "right", "+", "-", "0", "escape", "escape"] {
        cx.simulate_keystrokes(o.window.into(), key);
        cx.run_until_parked();
    }
    assert!(has(cx, &o, "live-canvas") && !has(cx, &o, "live-repo"), "escape leaves what is selected, then the level");
}

#[gpui_kit::test]
fn the_keyboard_alone_goes_through_the_live_flow(cx: &mut TestAppContext) {
    let o = open_with(cx, recorded_live(), seed_orgs);
    navigate(cx, &o, Module::Live);
    let press = |cx: &mut TestAppContext, keys: &[&str]| {
        for key in keys {
            cx.simulate_keystrokes(o.window.into(), key);
            cx.run_until_parked();
        }
    };
    press(cx, &["down", "enter"]);
    assert!(has(cx, &o, "live-repo") || has(cx, &o, "live-session"), "the graph took the keyboard when it opened");
    press(cx, &["escape", "escape"]);
    click(cx, &o, segment("live-mode", "2"));
    press(cx, &["down"]);
    assert!(has(cx, &o, "live-follow-one"), "the first row under its repository");
    press(cx, &["down", "up", "enter"]);
    assert!(has(cx, &o, "live-session"));
}

#[gpui_kit::test]
fn a_forjen_without_the_live_flow_says_what_it_needs(cx: &mut TestAppContext) {
    let gateway = Arc::new(recorded_org(true));
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Live);
    assert!(!has(cx, &o, "live-canvas"));
    assert_eq!(gateway.asked(&live_of("acme")), 0);
}
