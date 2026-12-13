use forjen_contract::live::{LiveCommit, LiveEdge, LiveFlow, LiveKind, LiveNode, LiveRelation, LiveState};

use super::layout::{self, Camera, Direction, NODE, Rect};
use super::scene::{self, Level, Only, Scene, View};
use super::{changes, moments, remember};

fn node(kind: LiveKind, id: &str, repo: &str, state: LiveState) -> LiveNode {
    LiveNode {
        id: id.into(),
        kind,
        repo: repo.into(),
        label: id.into(),
        state,
        why: String::new(),
        started: None,
        at: Some(100.),
        commit: String::new(),
        certified: None,
        commits: vec![],
        facts: Default::default(),
        url: String::new(),
        source: "git".into(),
        evidence: id.into(),
    }
}

fn edge(from: &str, to: &str, relation: LiveRelation) -> LiveEdge {
    LiveEdge { from: from.into(), to: to.into(), relation, basis: "b".into(), source: "git".into() }
}

/// Two repositories worked on by one session, and a quiet one.
fn flow() -> LiveFlow {
    use {LiveKind as K, LiveRelation as R, LiveState as S};
    let mut tree = node(K::Worktree, "tree-a", "api", S::Active);
    tree.facts.insert("integrated".into(), "not yet".into());
    tree.commits = vec![LiveCommit { commit: "abcdef123".into(), at: 90., subject: "made".into() }];
    LiveFlow {
        schema: 1,
        at: 100.,
        nodes: vec![
            node(K::Repository, "r-api", "api", S::Active),
            node(K::Repository, "r-quiet", "quiet", S::Idle),
            node(K::Repository, "r-web", "web", S::Idle),
            node(K::Session, "s1", "api", S::Active),
            node(K::Agent, "a1", "api", S::Done),
            node(K::Agent, "a2", "api", S::Done),
            node(K::Agent, "a3", "api", S::Active),
            tree,
            node(K::Worktree, "tree-old", "api", S::Idle),
            node(K::Worktree, "tree-old2", "api", S::Idle),
            node(K::Worktree, "tree-w", "web", S::Active),
            node(K::Candidate, "c1", "api", S::Failed),
            node(K::Verification, "v1", "api", S::Failed),
            node(K::Verification, "v2", "api", S::Passed),
            node(K::Branch, "dev", "api", S::Done),
            node(K::Branch, "main", "api", S::Done),
            node(K::Branch, "qmain", "quiet", S::Done),
            node(K::Deployment, "d1", "api", S::Passed),
            node(K::Served, "prod", "api", S::Passed),
        ],
        edges: vec![
            edge("s1", "a1", R::Started),
            edge("s1", "a2", R::Started),
            edge("a2", "a3", R::Started),
            edge("s1", "tree-a", R::WorksIn),
            edge("s1", "tree-w", R::WorksIn),
            edge("tree-a", "c1", R::Offered),
            edge("c1", "v1", R::Verified),
            edge("dev", "v2", R::Verified),
            edge("tree-old", "dev", R::Integrated),
            edge("dev", "main", R::Delivered),
            edge("main", "d1", R::Delivered),
            edge("d1", "prod", R::Delivered),
        ],
        ..LiveFlow::default()
    }
}

fn at(level: Level) -> View {
    View { level, ..View::default() }
}

fn item<'a>(scene: &'a Scene, id: &str) -> &'a scene::Item {
    scene.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{id} not in {:?}", scene.items.iter().map(|i| &i.id).collect::<Vec<_>>()))
}

#[test]
fn the_organization_is_a_lane_of_counts_for_each_repository_with_something_under_way() {
    let scene = scene::build(&flow(), &at(Level::Organization));
    assert_eq!(scene.lanes.iter().map(|l| l.repo.as_str()).collect::<Vec<_>>(), ["api", "web"]);
    assert_eq!(scene.quiet, ["quiet"], "named apart, not hidden");
    let agents = scene.items.iter().find(|i| i.kind == LiveKind::Agent).unwrap();
    assert_eq!((agents.label.as_str(), agents.state, agents.members.len()), ("3 agents", LiveState::Active, 3), "a group is as its most pressing");
    assert!(scene.links.iter().any(|l| scene.items[l.from].lane != scene.items[l.to].lane), "the session's work in the other repository is seen");
}

#[test]
fn a_repository_folds_what_ended_and_keeps_what_needs_someone() {
    let mut view = at(Level::Repository("api".into()));
    let scene = scene::build(&flow(), &view);
    assert!(item(&scene, "a3").members.len() == 1 && item(&scene, "tree-a").members.len() == 1);
    let done = scene.items.iter().find(|i| i.members.contains(&"a1".to_string())).unwrap();
    assert!(done.is_group() && done.members.contains(&"a2".to_string()));
    assert!(scene.items.iter().all(|i| i.id != "tree-w"), "another repository's are not here");
    assert_eq!(item(&scene, "dev").checks, [1, 0, 0], "a branch says its checks");
    assert!(scene.links.iter().all(|l| scene.items[l.from].stage <= scene.items[l.to].stage), "nothing is drawn back across the picture");
    assert!(item(&scene, "dev").stage < item(&scene, "main").stage);
    view.open.insert(done.id.clone());
    assert_eq!(item(&scene::build(&flow(), &view), "a1").members.len(), 1, "opened, each is drawn");
}

#[test]
fn a_session_shows_what_its_work_reached_in_every_repository_and_nothing_else() {
    let scene = scene::build(&flow(), &at(Level::Session("s1".into())));
    let shown: Vec<&str> = scene.items.iter().flat_map(|i| i.members.iter().map(String::as_str)).collect();
    for there in ["s1", "a3", "tree-a", "tree-w", "c1", "v1"] {
        assert!(shown.contains(&there), "{there} in {shown:?}");
    }
    assert!(!shown.contains(&"tree-old") && !shown.contains(&"d1"), "what others did is not its work: {shown:?}");
}

#[test]
fn a_path_never_turns_back_into_what_is_beside_it() {
    let mut told = flow();
    let path = scene::path(&told, "tree-old");
    assert!(path.contains("dev") && !path.contains("main") && !path.contains("prod"), "integrated is not released");
    assert!(scene::path(&told, "prod").contains("main") && !scene::path(&told, "prod").contains("tree-old"), "nor the other way");
    told.edges.push(edge("tree-old", "d1", LiveRelation::Delivered));
    let path = scene::path(&told, "tree-old");
    assert!(path.contains("d1") && path.contains("prod"), "what FORJEN says its work reached, it reached");
    assert!(!path.contains("tree-a") && !path.contains("s1"));
}

#[test]
fn a_word_of_a_newer_forjen_hides_nothing_else() {
    let mut told = serde_json::to_value(flow()).unwrap();
    told["nodes"][3]["state"] = "paused".into();
    told["nodes"][4]["kind"] = "incident".into();
    told["nodes"][7]["certified"] = "elsewhere".into();
    told["edges"][0]["relation"] = "mentions".into();
    told["new"] = 1.into();
    let read = super::read(told.to_string().as_bytes()).unwrap();
    assert_eq!((read.nodes.len(), read.edges.len()), (flow().nodes.len() - 1, flow().edges.len() - 1));
    assert_eq!((read.nodes[3].state, read.nodes[6].certified), (LiveState::Unknown, None));
    assert!(read.unknowns.last().unwrap().starts_with("2 thing(s)"));
    told["schema"] = 2.into();
    assert!(super::read(told.to_string().as_bytes()).is_err(), "another schema is another document");
    assert!(super::read(b"{").is_err());
}

#[test]
fn a_repository_whose_only_news_is_a_check_is_not_said_to_have_nothing_pending() {
    let mut told = flow();
    for state in [LiveState::Active, LiveState::Failed] {
        told.nodes.retain(|n| n.id != "vq");
        told.nodes.push(node(LiveKind::Verification, "vq", "quiet", state));
        let scene = scene::build(&told, &View::default());
        assert!(scene.quiet.is_empty() && scene.lanes.iter().any(|l| l.repo == "quiet"), "{state:?}");
    }
}

#[test]
fn what_begins_in_one_repository_moves_nothing_in_another() {
    let mut told = flow();
    told.nodes.retain(|n| n.kind != LiveKind::Agent);
    let place = |flow: &LiveFlow| {
        let scene = scene::build(flow, &View::default());
        let layout = layout::place(&scene);
        let of = scene.items.iter().zip(layout.nodes).filter(|(i, _)| scene.lanes[i.lane].repo == "api");
        of.map(|(i, r)| (i.id.clone(), (r.x, r.y))).collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = place(&told);
    told.nodes.push(node(LiveKind::Agent, "first", "web", LiveState::Active));
    assert_eq!(place(&told), before);
}

#[test]
fn a_filter_does_not_say_the_rest_has_nothing_pending() {
    let only = View { only: scene::Only::UnderWay, ..View::default() };
    assert!(scene::build(&flow(), &only).quiet.is_empty());
    assert_eq!(scene::build(&flow(), &View::default()).quiet, ["quiet"]);
}

#[test]
fn filters_and_search_say_what_matches_and_only_that() {
    let shown = |view: View| scene::build(&flow(), &view).items.iter().flat_map(|i| i.members.clone()).collect::<Vec<_>>();
    let attention = shown(View { only: Only::Attention, ..at(Level::Repository("api".into())) });
    assert_eq!(attention, ["c1", "v1"]);
    assert_eq!(shown(View { search: "ABCDEF".into(), ..View::default() }), ["tree-a"], "by a commit made there");
    assert!(shown(View { search: "nowhere".into(), ..View::default() }).is_empty());
}

#[test]
fn the_same_scene_is_the_same_picture_whatever_the_order_it_is_told_in() {
    for level in [Level::Organization, Level::Repository("api".into()), Level::Session("s1".into())] {
        let mut told = flow();
        let first = scene::build(&told, &at(level.clone()));
        told.nodes.reverse();
        told.edges.reverse();
        let second = scene::build(&told, &at(level));
        assert_eq!(layout::place(&first).nodes, layout::place(&second).nodes);
        assert_eq!(first.items.iter().map(|i| &i.id).collect::<Vec<_>>(), second.items.iter().map(|i| &i.id).collect::<Vec<_>>());
    }
}

#[test]
fn nothing_overlaps_and_a_change_below_moves_nothing_above() {
    let mut told = flow();
    let view = at(Level::Organization);
    let before = scene::build(&told, &view);
    let placed = layout::place(&before);
    for (i, a) in placed.nodes.iter().enumerate() {
        assert!(placed.nodes[i + 1..].iter().all(|b| !a.touches(b)), "{i} overlaps");
        assert!(placed.lanes[before.items[i].lane].touches(a));
    }
    told.nodes.push(node(LiveKind::Candidate, "c9", "web", LiveState::Waiting));
    let after = scene::build(&told, &view);
    let moved = layout::place(&after);
    for (i, was) in before.items.iter().enumerate().filter(|(_, i)| before.lanes[i.lane].repo == "api") {
        let now = after.items.iter().position(|a| a.id == was.id).unwrap();
        assert_eq!(moved.nodes[now], placed.nodes[i], "{} stays where it was", was.id);
    }
}

#[test]
fn arrows_follow_relations_sideways_and_rows_up_and_down() {
    let scene = scene::build(&flow(), &at(Level::Repository("api".into())));
    let placed = layout::place(&scene);
    let index = |id: &str| scene.items.iter().position(|i| i.id == id).unwrap();
    assert_eq!(layout::neighbour(&scene, &placed, index("tree-a"), Direction::Right), Some(index("c1")));
    assert_eq!(layout::neighbour(&scene, &placed, index("c1"), Direction::Left), Some(index("tree-a")));
    assert_eq!(layout::neighbour(&scene, &placed, index("s1"), Direction::Left), None);
}

#[test]
fn the_camera_keeps_what_is_under_the_pointer_and_moves_no_more_than_it_must() {
    let camera = Camera { x: 30., y: -10., zoom: 0.8 };
    let under = camera.to_picture(200., 150.);
    let (x, y) = camera.zoomed(1.5, 200., 150.).to_screen(under.0, under.1);
    assert!((x - 200.).abs() < 0.01 && (y - 150.).abs() < 0.01);
    assert_eq!(camera.zoomed(1000., 0., 0.).zoom, layout::ZOOM.1);
    let seen = Rect { x: 50., y: 50., w: NODE.0, h: NODE.1 };
    assert_eq!(Camera::default().showing(&seen, (800., 600.)), Camera::default());
    let far = Rect { x: 5000., ..seen };
    let moved = Camera::default().showing(&far, (800., 600.));
    assert!(moved.to_screen(far.x + far.w, 0.).0 <= 800. && moved.y == 0.);
    let whole = Camera::fitting((4000., 1000.), (800., 600.));
    assert!(whole.to_screen(4000., 1000.).0 <= 800.5 && whole.zoom < 1.);
    assert_eq!(Camera::fitting((0., 0.), (800., 600.)), Camera::default());
}

#[test]
fn what_changed_between_two_readings_is_said_once() {
    let old = flow();
    let mut new = flow();
    new.at = 160.;
    new.nodes[3].state = LiveState::Idle;
    new.nodes[7].commits.insert(0, LiveCommit { commit: "fff".into(), at: 150., subject: "more".into() });
    new.nodes.push(node(LiveKind::Pull, "p1", "api", LiveState::Waiting));
    let said = changes(&old, &new);
    assert_eq!(
        said.iter().map(|c| (c.id.as_str(), c.before, c.commits)).collect::<Vec<_>>(),
        [("s1", Some(LiveState::Active), 0), ("tree-a", Some(LiveState::Active), 1), ("p1", None, 0)]
    );
    assert!(changes(&new, &new).is_empty());
    let source = |state: &str| forjen_contract::live::LiveSource { name: "orca".into(), state: state.into(), newest: None, detail: String::new() };
    let mut late = new.clone();
    late.nodes.push(LiveNode { source: "orca".into(), ..node(LiveKind::Pull, "p2", "api", LiveState::Done) });
    new.sources = vec![source("absent")];
    assert!(changes(&new, &late).is_empty(), "what a source says the first time it answers was there already");
    new.sources = vec![source("read")];
    assert_eq!(changes(&new, &late).len(), 1);
    let mut kept = Default::default();
    (0..100).for_each(|_| remember(&mut kept, said.clone()));
    assert_eq!((kept.len(), kept[0].id.as_str()), (super::KEPT, "s1"));
}

#[test]
fn the_time_line_holds_each_commit_and_leaves_out_what_only_exists() {
    let all = moments(&flow(), |_| true);
    assert!(all.iter().any(|m| m.id == "tree-a" && m.at == 90. && m.state.is_none()));
    assert!(!all.iter().any(|m| matches!(m.kind, LiveKind::Repository | LiveKind::Branch)));
    assert!(all.windows(2).all(|w| w[0].at >= w[1].at));
}

/// A picture ten times larger than the largest seen is placed within one frame at 120 Hz.
#[test]
#[ignore = "a measurement: cargo test --release -p forjen-desktop-core -- --ignored --nocapture"]
fn how_long_a_large_scene_takes() {
    use std::time::Instant;
    for repos in [20, 100, 400] {
        let mut big = LiveFlow::default();
        for r in 0..repos {
            let one = flow();
            let name = |id: &str| format!("{id}-{r:03}");
            big.nodes.extend(one.nodes.into_iter().map(|n| LiveNode { id: name(&n.id), repo: name(&n.repo), ..n }));
            big.edges.extend(one.edges.into_iter().map(|e| LiveEdge { from: name(&e.from), to: name(&e.to), ..e }));
        }
        let mut times: Vec<f64> = (0..50)
            .map(|_| {
                let start = Instant::now();
                let scene = scene::build(&big, &View { only: Only::Everything, ..View::default() });
                std::hint::black_box(layout::place(&scene));
                start.elapsed().as_secs_f64() * 1000.
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{} nodes, {} edges: p50 {:.2} ms, p95 {:.2} ms", big.nodes.len(), big.edges.len(), times[25], times[47]);
    }
}
