use forjen_contract::live::{LiveCommit, LiveEdge, LiveFlow, LiveKind, LiveNode, LiveRelation, LiveState};

use super::board::{self, Group, Step};
use super::{changes, remember};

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
    assert!(read.unknowns.last().unwrap().starts_with("2 things"));
    told["schema"] = 2.into();
    assert!(super::read(told.to_string().as_bytes()).is_err(), "another schema is another document");
    assert!(super::read(b"{").is_err());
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

/// The board of the flow with some of it changed.
fn board_of(change: impl FnOnce(&mut LiveFlow)) -> board::Board {
    let mut told = flow();
    change(&mut told);
    board::build(&told)
}

fn set(flow: &mut LiveFlow, id: &str, state: LiveState) {
    flow.nodes.iter_mut().find(|n| n.id == id).unwrap().state = state;
}

#[test]
fn a_session_and_what_it_works_on_in_two_repositories_is_one_piece_of_work() {
    let board = board_of(|_| ());
    let work: Vec<_> = board.of(Group::Working).collect();
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].who, "git, working with 1 helper", "only who is working now, started by another helper too");
    assert_eq!(work[0].parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["tree-a"], "a tree with nothing made is not work");
    let part = &work[0].parts[0];
    assert_eq!(part.steps, [Step::Done, Step::Failed, Step::Done, Step::NotYet, Step::NotYet]);
    assert_eq!((part.says.as_str(), part.checks.as_slice()), ("V1 failed", ["v1".to_string()].as_slice()));
}

#[test]
fn a_piece_is_called_as_its_own_branch_and_not_as_the_repositorys_checkout() {
    let board = board_of(|f| {
        let mut main = node(LiveKind::Worktree, "tree-main", "web", LiveState::Active);
        main.label = "main".into();
        main.at = Some(1000.);
        main.facts = [("main checkout", "yes"), ("uncommitted", "3")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        f.nodes.push(main);
        f.edges.push(edge("s1", "tree-main", LiveRelation::WorksIn));
    });
    let work = board.of(Group::Working).next().unwrap();
    assert_eq!((work.title.as_str(), work.parts.len()), ("Tree a", 2));
}

#[test]
fn what_failed_needs_a_person_only_when_nobody_is_on_it() {
    assert!(board_of(|_| ()).of(Group::NeedsYou).next().is_none(), "who works on it sees it");
    let board = board_of(|f| set(f, "s1", LiveState::Idle));
    let work = board.of(Group::NeedsYou).next().unwrap();
    assert_eq!(work.needs, "V1 failed in api, and nobody is on it");
    let board = board_of(|f| set(f, "s1", LiveState::Blocked));
    assert_eq!(board.of(Group::NeedsYou).next().unwrap().needs, "git is waiting for your answer");
}

#[test]
fn a_check_of_an_earlier_commit_is_not_said_of_the_current_one() {
    let board = board_of(|f| {
        set(f, "s1", LiveState::Idle);
        for (id, commit) in [("tree-a", "new"), ("c1", "old"), ("v1", "old")] {
            f.nodes.iter_mut().find(|n| n.id == id).unwrap().commit = commit.into();
        }
    });
    let work = board.of(Group::Stopped).next().unwrap();
    assert_eq!(work.parts[0].steps[1], Step::NotYet);
    assert_eq!(work.parts[0].checks, ["v1"], "it is still there to be read");
}

#[test]
fn merged_and_released_are_only_what_forjen_relates() {
    let merged = board_of(|f| f.edges.push(edge("tree-a", "dev", LiveRelation::Integrated)));
    let part = |b: &board::Board| b.part("tree-a").unwrap().1.clone();
    assert_eq!((part(&merged).steps[3], part(&merged).steps[4]), (Step::Done, Step::NotYet), "that its branch is released says nothing of it");
    assert_eq!(part(&merged).says, "Merged into dev");
    let released = board_of(|f| f.edges.push(edge("tree-a", "d1", LiveRelation::Delivered)));
    assert_eq!(part(&released).steps[4], Step::Done);
}

#[test]
fn what_is_not_counted_yet_is_never_taken_as_all_committed() {
    let counting = |f: &mut LiveFlow| {
        set(f, "s1", LiveState::Idle);
        let tree = f.nodes.iter_mut().find(|n| n.id == "tree-a").unwrap();
        tree.facts.insert("uncommitted".into(), "counting".into());
    };
    let part = |b: &board::Board| b.part("tree-a").unwrap().1.clone();
    let merged = board_of(|f| {
        counting(f);
        f.edges.push(edge("tree-a", "dev", LiveRelation::Integrated));
    });
    assert_eq!((part(&merged).says.as_str(), part(&merged).steps[0]), ("Merged into dev; counting files not committed", Step::NotYet));
    assert_eq!(merged.left_out, ["Counting files not committed in 1 working tree"]);
    let alone = board_of(|f| {
        counting(f);
        f.edges.retain(|e| e.from == "s1");
    });
    assert_eq!(part(&alone).says, "Counting files not committed");
}

#[test]
fn a_shared_branch_that_fails_needs_a_person_and_an_old_answer_is_not_shown_as_now() {
    let board = board_of(|f| {
        set(f, "v2", LiveState::Failed);
        f.at = 1e6;
        let mut pull = node(LiveKind::Pull, "p1", "api", LiveState::Waiting);
        pull.facts.insert("asked at".into(), "100".into());
        f.nodes.push(pull);
    });
    assert!(board.of(Group::NeedsYou).any(|w| w.title == "V2 is failing on dev"));
    assert!(board.part("p1").is_none() && board.left_out[0].starts_with("1 open pull request"), "{:?}", board.left_out);
}

#[test]
fn what_stopped_before_the_window_is_apart() {
    let board = board_of(|f| {
        set(f, "s1", LiveState::Idle);
        f.nodes.retain(|n| !matches!(n.id.as_str(), "c1" | "v1"));
        f.since = 95.;
        f.nodes.iter_mut().for_each(|n| n.at = n.at.map(|_| 10.));
    });
    assert_eq!((board.work.len(), board.older.len()), (0, 1));
}

#[test]
fn one_branch_in_two_repositories_with_nobody_on_it_is_one_piece() {
    let board = board_of(|f| {
        for repo in ["api", "web"] {
            let mut tree = node(LiveKind::Worktree, &format!("t-{repo}"), repo, LiveState::Idle);
            tree.label = "chore/licences".into();
            tree.facts.insert("ahead".into(), "1".into());
            f.nodes.push(tree);
        }
    });
    let work = board.of(Group::Stopped).next().unwrap();
    assert_eq!((work.title.as_str(), work.parts.len()), ("Licences", 2));
}

#[test]
fn what_several_sessions_do_alike_is_one_card_that_counts_them() {
    let board = board_of(|f| {
        for (session, repo, mark) in [("s2", "api", "c10a47"), ("s3", "web", "be892a")] {
            f.nodes.push(node(LiveKind::Session, session, repo, LiveState::Done));
            let mut tree = node(LiveKind::Worktree, &format!("t-{repo}"), repo, LiveState::Idle);
            tree.label = format!("claude/update-notice-{mark}");
            tree.facts.insert("ahead".into(), "1".into());
            f.nodes.push(tree);
            f.edges.push(edge(session, &format!("t-{repo}"), LiveRelation::WorksIn));
        }
        for session in ["s4", "s5"] {
            f.nodes.push(node(LiveKind::Session, session, "quiet", LiveState::Active));
        }
    });
    let stopped: Vec<_> = board.of(Group::Stopped).map(|w| (w.title.as_str(), w.who.as_str(), w.parts.len())).collect();
    assert_eq!(stopped, [("Update notice", "2 sessions of git", 2)]);
    let looking: Vec<_> = board.of(Group::Working).filter(|w| w.parts.is_empty()).map(|w| (w.title.as_str(), w.who.as_str())).collect();
    assert_eq!(looking, [("Looking into quiet", "2 sessions of git")]);
}

#[test]
fn the_same_flow_is_the_same_board_whatever_the_order_it_is_told_in() {
    assert_eq!(
        board_of(|_| ()),
        board_of(|f| {
            f.nodes.reverse();
            f.edges.reverse();
        })
    );
}

#[test]
fn a_branch_is_said_in_words() {
    for (branch, said) in [
        ("claude/update-notice-be892a", "Update notice"),
        ("feat/rate-limits", "Rate limits"),
        ("fix/facade", "Facade"),
        ("batch-2afeb0a2ae1f-286e522e51c5062c", "Batch 2afeb0a2"),
        ("2afeb0a2", "2afeb0a2"),
    ] {
        assert_eq!(board::title(branch), said);
    }
}
