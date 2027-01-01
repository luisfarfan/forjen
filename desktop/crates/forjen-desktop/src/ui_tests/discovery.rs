//! From what repeats to a skill: the brief a person copies for an agent, and the proposals of the
//! organization chosen, which wait for that person.

use forjen_desktop_core::request::Request as R;

use super::*;

const FOUND: &str = r#"{"schema":1,"pack":"house","opportunities":[
    {"kind":"create","summary":"7 session(s) ran `build` → `sign`","skills":["flow-build-sign"],"support":7,"basis":"measured","evidence":["t:1","t:2"]},
    {"kind":"modify","summary":"api ends in trouble","skills":["api"],"support":4,"basis":"association","evidence":["t:2"]}]}"#;
const SESSIONS: &str = "{\"id\":\"t:1\",\"repo\":\"web\",\"started\":10.0}\n{\"id\":\"t:2\",\"repo\":\"billing\",\"started\":20.0}\n";
const PROPOSALS: &str = r#"{"schema":1,"proposals":[
    {"id":"p-acme","pack":"house","kind":"create","state":"evaluated","summary":"Sign a build","skills":["sign"],"author":{"kind":"agent","name":"claude"}},
    {"id":"p-draft","pack":"house","kind":"modify","state":"draft","summary":"Errors","skills":["api"],"author":{"kind":"agent","name":"claude"}}]}"#;

fn found() -> R {
    R::LabOpportunities { since_days: 30, pack: "house".into() }
}

/// The lab of acme, which this machine's own lab (without an organization) knows nothing of.
fn recorded_acme() -> Recording {
    let catalog = r#"{"schema":1,"packs":[{"name":"core","version":"0.1.0","origin":"embedded","valid":true,"skills":["review"]},{"name":"house","version":"1.1.0","origin":"local","valid":true,"skills":["api"]}]}"#;
    recorded_lab()
        .answer(&args(&found()), 0, FOUND)
        .answer(&for_org("acme", R::PackCatalog), 0, catalog)
        .answer(&for_org("acme", found()), 0, FOUND)
        .answer(&for_org("acme", R::LabSessions { since_days: 30 }), 0, SESSIONS)
        .answer(&for_org("acme", R::LabProposals), 0, PROPOSALS)
}

fn copied(cx: &mut TestAppContext, o: &Opened, id: &'static str) -> String {
    click(cx, o, id);
    cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default()
}

#[gpui_kit::test]
fn a_brief_is_copied_and_nothing_is_sent(cx: &mut TestAppContext) {
    let gateway = Arc::new(recorded_acme());
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Skills);

    let first = copied(cx, &o, "brief-0");
    assert!(first.contains("- t:2 (billing)\n- t:1 (web)"), "where each session was, the latest first:\n{first}");
    assert!(first.contains("FORJEN_ORG=acme forjen lab propose 1 --pack house --consumers"), "{first}");
    assert!(first.contains("Run it from `/work/acme-harness`"), "the harness Settings names for acme: {first}");
    let second = copied(cx, &o, "brief-1");
    assert!(second.contains("lab propose 2 --pack house --expect") && second.contains("api ends in trouble"), "{second}");
    let skill = copied(cx, &o, "improve-house-api");
    assert!(skill.contains("--kind modify --skill api"), "{skill}");
    assert!(!has(cx, &o, "improve-core-review"), "a skill that ships inside FORJEN is not changed from here");
    assert!(copied(cx, &o, "brief-search").contains("what I ask"));

    assert!(!dialog_open(cx, &o));
    assert!(o.hub.read_with(cx, |hub, _| hub.ops.audit.entries().is_empty()), "copying changes nothing");
    assert!(!has(cx, &o, "propose-1") && !has(cx, &o, "propose-2"), "no change is made as an organization");
}

/// The screen reads changes first and then the most seen, but `lab propose` takes the number of FORJEN's list.
#[gpui_kit::test]
fn a_list_in_another_order_keeps_forjen_s_numbers_and_shows_five_first(cx: &mut TestAppContext) {
    let new = |i: usize| {
        let support = 10 + i;
        format!(
            r#"{{"kind":"create","summary":"{support} session(s) ran `build{i}` → `sign` in this order, and no skill speaks of it","skills":["flow-{i}"],"support":{support},"basis":"measured","evidence":["t:{i}"]}}"#
        )
    };
    let modify = r#"{"kind":"modify","summary":"api ends in trouble","skills":["api"],"support":4,"basis":"association","evidence":["t:2"]}"#;
    let list: Vec<String> = (1..=6).map(new).chain([modify.to_owned()]).collect();
    let many = format!(r#"{{"schema":1,"pack":"house","opportunities":[{}]}}"#, list.join(","));
    let o = open_shared(cx, Arc::new(recorded_acme().answer(&for_org("acme", found()), 0, &many)), seed_orgs);
    navigate(cx, &o, Module::Skills);

    // FORJEN's seventh is a change: first here. Its first two are the least seen: the ones left out.
    assert!(has(cx, &o, "brief-6") && has(cx, &o, "brief-2"));
    assert!(!has(cx, &o, "brief-1") && !has(cx, &o, "brief-0"));
    assert!(copied(cx, &o, "brief-6").contains("lab propose 7 --pack house --expect"));
    let most_seen = copied(cx, &o, "brief-5");
    assert!(most_seen.contains("lab propose 6 --pack house") && most_seen.contains("`build6`"), "{most_seen}");

    click(cx, &o, "opportunities-more");
    let last = copied(cx, &o, "brief-0");
    assert!(last.contains("lab propose 1 --pack house") && last.contains("`build1`"), "{last}");
    click(cx, &o, "opportunities-more");
    assert!(!has(cx, &o, "brief-0"));
}

#[gpui_kit::test]
fn a_draft_is_offered_from_here_only_where_forjen_can_make_it(cx: &mut TestAppContext) {
    // The sessions could not be read here: the list is shown all the same, with their ids.
    let o = open_shared(cx, Arc::new(recorded_acme()), |_| {});
    navigate(cx, &o, Module::Skills);
    assert!(!has(cx, &o, "propose-1"), "a new skill needs who receives it, which only its brief settles");
    assert!(has(cx, &o, "propose-2"));
    assert!(copied(cx, &o, "brief-0").contains("- t:1\n- t:2"));
}

#[gpui_kit::test]
fn the_proposals_are_the_organization_s_and_leave_with_it(cx: &mut TestAppContext) {
    let gateway = Arc::new(recorded_acme());
    let o = open_shared(cx, gateway.clone(), seed_orgs);
    navigate(cx, &o, Module::Evolution);
    assert_eq!(gateway.asked(&args(&R::LabProposals)), 0, "never the machine's while an organization is chosen");
    let approve = copied(cx, &o, "approve-command-p-acme");
    assert_eq!(approve, "cd /work/acme-harness && FORJEN_ORG=acme forjen lab review p-acme --approve --reason 'write why here'");
    assert!(copied(cx, &o, "reject-command-p-acme").contains(" --reject --reason "));
    assert_eq!(copied(cx, &o, "next-p-draft"), "cd /work/acme-harness && FORJEN_ORG=acme forjen lab evaluate p-draft");
    assert!(!has(cx, &o, "evaluate-p-draft"), "no change is made as an organization");

    o.hub.update(cx, |hub, _| {
        hub.selected_project = Some("/work/api".into());
        assert_eq!(crate::views::lab::review_folder(hub), std::path::Path::new("/work/acme-harness"), "the harness, whatever project is open");
    });

    o.hub.update(cx, |hub, _| hub.lab.forget_org_reads());
    o.hub.read_with(cx, |hub, _| assert!(hub.lab.proposals.value().is_none(), "another organization never sees them"));
}

#[gpui_kit::test]
fn without_a_harness_the_commands_name_no_folder_and_the_terminal_opens_the_project(cx: &mut TestAppContext) {
    use forjen_desktop_core::settings::{OrgEntry, Settings};
    let acme = OrgEntry { name: "acme".into(), ..Default::default() };
    let seed = |dir: &std::path::Path| Settings { organizations: vec![acme], ..Default::default() }.save(dir).unwrap();
    let o = open_shared(cx, Arc::new(recorded_acme()), seed);
    navigate(cx, &o, Module::Evolution);
    assert_eq!(copied(cx, &o, "next-p-draft"), "FORJEN_ORG=acme forjen lab evaluate p-draft");
    assert!(copied(cx, &o, "approve-command-p-acme").starts_with("FORJEN_ORG=acme forjen lab review p-acme --approve"));
    o.hub.update(cx, |hub, _| {
        hub.selected_project = Some("/work/api".into());
        assert_eq!(crate::views::lab::review_folder(hub), std::path::Path::new("/work/api"));
        hub.selected_project = None;
        assert_eq!(Some(crate::views::lab::review_folder(hub)), std::env::var_os("HOME").map(std::path::PathBuf::from));
    });
}
