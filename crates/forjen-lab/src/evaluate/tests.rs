use std::collections::BTreeMap;

use forjen_contract::lab::{EvalLevel, EvalVerdict, ProposalKind};

use super::*;

fn skill(name: &str, description: &str) -> SkillInfo {
    let text = format!("---\nname: {name}\ndescription: {description}\n---\n# {name}\n\n## Steps\n\nRun `forjen verify`.\n");
    SkillInfo { pack: "p".into(), name: name.into(), version: "1.0.0".into(), description: description.into(), text, critical: false }
}

fn inventory() -> Vec<SkillInfo> {
    vec![
        skill("release", "Prepare a release: bump versions, write the changelog, tag"),
        skill("deploy", "Diagnose a failing deployment on the cluster"),
    ]
}

const SUITE: &str = r#"
schema = 1
skill = "release"

[[case]]
id = "has-steps"
kind = "document"
[[case.check]]
op = "section_contains"
arg = "Steps::forjen verify"

[[case]]
id = "routes-release"
kind = "trigger"
query = "bump the versions and write the changelog"

[[case]]
id = "not-deploys"
kind = "trigger"
query = "the deployment is failing on the cluster"
expect = "avoid"
"#;

fn suite() -> Vec<Suite> {
    vec![Suite::parse(SUITE).unwrap().0]
}

fn verdicts(checks: &[forjen_contract::lab::EvalCheck]) -> Vec<(String, EvalVerdict)> {
    checks.iter().map(|c| (c.name.clone(), c.verdict)).collect()
}

fn modify(text: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("skills/release/SKILL.md".to_string(), text.to_string())])
}

#[test]
fn reads_front_matter_however_it_is_written() {
    assert_eq!(front_matter("---\nname: a\ndescription: \"b: c\"\n---\n"), Some(("a".into(), "b: c".into())));
    assert_eq!(front_matter("---\nname: a\ndescription: >\n  one\n  two\nlicense: x\n---\n"), Some(("a".into(), "one two".into())));
    assert_eq!(front_matter("# no front matter"), None);
}

#[test]
fn a_good_modification_passes_every_check() {
    let skills = ["release".to_string()];
    let files = modify(
        "---\nname: release\ndescription: Prepare a release: bump versions, write the changelog, tag it\n---\n## Steps\n\nRun `forjen verify` first.\n",
    );
    let inventory = inventory();
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suite(), None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    assert!(outcome.comparison.is_none());
    assert_eq!((outcome.level, outcome.required), (EvalLevel::NoRegression, EvalLevel::NoRegression), "the cases held, none was gained");
}

#[test]
fn a_candidate_may_not_touch_anything_but_its_skills() {
    let skills = ["release".to_string()];
    let mut files = modify(&inventory()[0].text);
    files.insert("pack.toml".into(), "name = \"p\"".into());
    files.insert("skills/deploy/SKILL.md".into(), inventory()[1].text.clone());
    let inventory = inventory();
    let removes = ["suites/release.toml".to_string()];
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &files, removes: &removes, inventory: &inventory };
    let outcome = evaluate(&subject, &suite(), None, Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Fail, EvalLevel::None));
    let scope = outcome.checks.iter().find(|c| c.name == "scope").unwrap();
    assert!(
        scope.detail.contains("pack.toml") && scope.detail.contains("skills/deploy") && scope.detail.contains("suites/release.toml"),
        "{}",
        scope.detail
    );
}

#[test]
fn a_draft_or_a_description_that_lost_its_requests_fails() {
    let skills = ["release".to_string()];
    let inventory = inventory();
    let draft = modify("---\nname: release\ndescription: Releases\n---\n## Steps\n\nRun `forjen verify`. TODO(forjen): write the rest\n");
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &draft, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suite(), None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Fail);
    let failed: Vec<String> = verdicts(&outcome.checks).into_iter().filter(|(_, v)| *v == EvalVerdict::Fail).map(|(n, _)| n).collect();
    assert_eq!(failed, ["document", "trigger-cases:release"]);
}

#[test]
fn without_a_suite_only_the_form_is_judged_and_that_is_not_a_pass() {
    let skills = ["release".to_string()];
    let inventory = inventory();
    let files = modify(&inventory[0].text);
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &[], None, Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Unable, EvalLevel::Structural));
    let level = outcome.checks.iter().find(|c| c.name == "level").expect("the missing level is said");
    assert!(level.detail.contains("structural") && level.detail.contains("no-regression"), "{}", level.detail);
}

#[test]
fn a_retirement_is_judged_by_the_suites_of_the_skills_that_stay() {
    let skills = ["deploy".to_string()];
    let inventory = inventory();
    let removes = ["skills/deploy/SKILL.md".to_string()];
    let files = BTreeMap::new();
    let subject = Subject { kind: ProposalKind::Retire, skills: &skills, files: &files, removes: &removes, inventory: &inventory };
    let deploy_suite =
        Suite::parse("schema = 1\nskill = \"deploy\"\n[[case]]\nid = \"d\"\nkind = \"trigger\"\nquery = \"deployment failing\"\n").unwrap().0;
    let mut suites = suite();
    suites.push(deploy_suite);
    let outcome = evaluate(&subject, &suites, None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    assert_eq!((outcome.level, outcome.required), (EvalLevel::NoRegression, EvalLevel::Structural));
    assert!(!outcome.checks.iter().any(|c| c.name.ends_with(":deploy")), "the retired skill's own cases are not judged");
}

#[test]
fn replayed_cases_compare_both_answers_and_refuse_a_regression() {
    let text = format!(
        "{SUITE}\n[[case]]\nid = \"r1\"\nkind = \"replay\"\nquery = \"q\"\n[[case.check]]\nop = \"contains\"\narg = \"forjen verify\"\n\n[[case]]\nid = \"r2\"\nkind = \"replay\"\nquery = \"q\"\n[[case.check]]\nop = \"contains\"\narg = \"changelog\"\n"
    );
    let suites = vec![Suite::parse(&text).unwrap().0];
    let skills = ["release".to_string()];
    let inventory = inventory();
    let files = modify(&inventory[0].text);
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &files, removes: &[], inventory: &inventory };
    assert_eq!(evaluate(&subject, &suites, None, Vec::new()).verdict, EvalVerdict::Unable, "replayed cases without answers");
    let answers = |a: &str, b: &str| BTreeMap::from([("release/r1".to_string(), a.to_string()), ("release/r2".to_string(), b.to_string())]);
    let better = Answers { baseline: answers("ran forjen verify", "nothing"), candidate: answers("ran forjen verify", "wrote the changelog") };
    let outcome = evaluate(&subject, &suites, Some(&better), Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass);
    let comparison = outcome.comparison.unwrap();
    assert_eq!((comparison.better, comparison.worse, comparison.delta), (1, 0, 0.5));
    assert_eq!(outcome.level, EvalLevel::NoRegression, "one case better of two is no evidence of an improvement");
    let traded = Answers { baseline: answers("ran forjen verify", "nothing"), candidate: answers("nothing", "wrote the changelog") };
    assert_eq!(evaluate(&subject, &suites, Some(&traded), Vec::new()).verdict, EvalVerdict::Fail, "a case that got worse is not paid for by another");
}

/// A suite of `skill` with one replayed case, `r`, and one of its text that only a section `section` holds.
fn replayed(skill: &str, section: &str) -> Suite {
    let text = format!(
        "schema = 1\nskill = \"{skill}\"\n[[case]]\nid = \"text\"\nkind = \"document\"\n[[case.check]]\nop = \"section_present\"\narg = \"{section}\"\n\
         [[case]]\nid = \"r\"\nkind = \"replay\"\nquery = \"q\"\n[[case.check]]\nop = \"contains\"\narg = \"done\"\n"
    );
    Suite::parse(&text).unwrap().0
}

fn answered(baseline: &[(&str, &str)], candidate: &[(&str, &str)]) -> Answers {
    let side = |list: &[(&str, &str)]| list.iter().map(|(k, v)| (format!("{k}/r"), v.to_string())).collect();
    Answers { baseline: side(baseline), candidate: side(candidate) }
}

fn found<'a>(outcome: &'a Outcome, name: &str) -> &'a forjen_contract::lab::EvalCheck {
    outcome.checks.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", outcome.checks))
}

#[test]
fn answers_are_asked_only_for_the_skills_a_proposal_changes() {
    let suites = [replayed("release", "Steps"), replayed("deploy", "Steps")];
    let inventory = inventory();
    let (changed, files) = (["release".to_string()], modify(&inventory[0].text));
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suites, Some(&answered(&[("release", "done")], &[("release", "done")])), Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    assert_eq!(outcome.comparison.as_ref().unwrap().cases, 1, "only its own case is compared");
    let worse = evaluate(&subject, &suites, Some(&answered(&[("release", "done")], &[("release", "no")])), Vec::new());
    assert_eq!(found(&worse, "replay-cases").verdict, EvalVerdict::Fail, "its own case still may not get worse");
    let none = evaluate(&subject, &suites, Some(&answered(&[("deploy", "done")], &[("deploy", "done")])), Vec::new());
    assert_eq!(found(&none, "replay-cases").detail, "no answer for release/r", "its own answers are still required");

    // A consolidation changes the skill that stays and every one it folds in.
    let both = ["release".to_string(), "deploy".to_string()];
    let removes = ["skills/deploy/SKILL.md".to_string()];
    let subject = Subject { kind: ProposalKind::Consolidate, skills: &both, files: &files, removes: &removes, inventory: &inventory };
    let outcome = evaluate(&subject, &suites, Some(&answered(&[("release", "done")], &[("release", "done")])), Vec::new());
    assert_eq!(found(&outcome, "replay-cases").detail, "no answer for deploy/r");
}

#[test]
fn a_skill_without_cases_is_not_judged_by_the_answers_of_another() {
    let inventory = inventory();
    let (changed, files) = (["release".to_string()], modify(&inventory[0].text));
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &files, removes: &[], inventory: &inventory };
    let answers = answered(&[("deploy", "done")], &[("deploy", "done")]);
    let outcome = evaluate(&subject, &[replayed("deploy", "Steps")], Some(&answers), Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Unable, EvalLevel::Structural), "{:?}", outcome.checks);
}

#[test]
fn a_case_that_fails_today_blocks_only_the_skill_it_is_about() {
    let inventory = inventory();
    let suites = [suite().remove(0), replayed("deploy", "Rollback")];
    let (changed, files) = (["release".to_string()], modify(&inventory[0].text));
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suites, None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    let said = &found(&outcome, "document-cases:deploy").detail;
    assert!(said.contains("does not change: text: 0% of its checks hold (today: 0%)"), "the failure is still said: {said}");

    // The same case, of a skill the proposal does change, blocks: failing today is no excuse there.
    let changed = ["deploy".to_string()];
    let files = BTreeMap::from([("skills/deploy/SKILL.md".to_string(), inventory[1].text.clone())]);
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suites, Some(&answered(&[("deploy", "done")], &[("deploy", "done")])), Vec::new());
    assert_eq!(found(&outcome, "document-cases:deploy").verdict, EvalVerdict::Fail);
}

#[test]
fn the_requests_of_a_skill_the_pack_does_not_have_wait_for_the_proposal_that_creates_it() {
    let inventory = inventory();
    let triggers = |skill: &str, query: &str| {
        Suite::parse(&format!("schema = 1\nskill = \"{skill}\"\n[[case]]\nid = \"t\"\nkind = \"trigger\"\nquery = \"{query}\"\n")).unwrap().0
    };
    let mut suites = vec![suite().remove(0), triggers("notes", "summarize the team meeting")];
    let (changed, files) = (["release".to_string()], modify(&inventory[0].text));
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &files, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suites, None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    let said = &found(&outcome, "trigger-cases:notes").detail;
    assert!(said.starts_with("the pack does not have this skill: t: ") && said.ends_with("leads to no skill"), "{said}");

    // The proposal that creates it answers for them.
    let created = ["notes".to_string()];
    let text = "---\nname: notes\ndescription: Water the plants\n---\n# notes\n".to_string();
    let files = BTreeMap::from([("skills/notes/SKILL.md".to_string(), text)]);
    let subject = Subject { kind: ProposalKind::Create, skills: &created, files: &files, removes: &[], inventory: &inventory };
    assert_eq!(found(&evaluate(&subject, &suites, None, Vec::new()), "trigger-cases:notes").verdict, EvalVerdict::Fail);

    // A skill the pack has still may not lose a request to the description of another.
    suites.push(triggers("deploy", "deployment failing tonight"));
    let greedy = modify(
        "---\nname: release\ndescription: Prepare a release, write the changelog, bump versions; deployment failing tonight\n---\n## Steps\n\nRun `forjen verify`.\n",
    );
    let subject = Subject { kind: ProposalKind::Modify, skills: &changed, files: &greedy, removes: &[], inventory: &inventory };
    let outcome = evaluate(&subject, &suites, None, Vec::new());
    assert_eq!((outcome.verdict, found(&outcome, "trigger-cases:deploy").verdict), (EvalVerdict::Fail, EvalVerdict::Fail), "{:?}", outcome.checks);
}

#[test]
fn a_new_skill_is_not_judged_without_a_replayed_case_of_its_own() {
    let inventory = vec![inventory().remove(1)];
    let (created, files) = (["release".to_string()], modify(&self::inventory()[0].text));
    let subject = Subject { kind: ProposalKind::Create, skills: &created, files: &files, removes: &[], inventory: &inventory };
    let others = answered(&[("deploy", "done")], &[("deploy", "done")]);
    let outcome = evaluate(&subject, &[suite().remove(0), replayed("deploy", "Steps")], Some(&others), Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Unable, EvalLevel::Structural), "{:?}", outcome.checks);
    assert!(found(&outcome, "replay-cases").detail.contains("needs a replayed case of its own"));
    let answers = answered(&[("release", "no")], &[("release", "done")]);
    let outcome = evaluate(&subject, &[replayed("release", "Steps")], Some(&answers), Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
}

#[test]
fn an_improvement_is_shown_by_cases_that_hold_now_and_did_not_before() {
    let skills = ["release".to_string()];
    let narrow = vec![skill("release", "Tagging"), inventory()[1].clone()];
    let files = modify(&inventory()[0].text);
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &files, removes: &[], inventory: &narrow };
    let outcome = evaluate(&subject, &suite(), None, Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Pass, EvalLevel::Improvement), "{:?}", outcome.checks);

    // Replayed answers: ten cases better, none worse, is an interval above zero.
    let mut text = SUITE.to_string();
    for i in 0..10 {
        text.push_str(&format!("\n[[case]]\nid = \"r{i}\"\nkind = \"replay\"\nquery = \"q\"\n[[case.check]]\nop = \"contains\"\narg = \"tagged\"\n"));
    }
    let suites = vec![Suite::parse(&text).unwrap().0];
    let same = modify(&inventory()[0].text);
    let today = inventory();
    let subject = Subject { kind: ProposalKind::Modify, skills: &skills, files: &same, removes: &[], inventory: &today };
    let side = |answer: &str| (0..10).map(|i| (format!("release/r{i}"), answer.to_string())).collect::<BTreeMap<_, _>>();
    let answers = Answers { baseline: side("nothing"), candidate: side("tagged it") };
    let outcome = evaluate(&subject, &suites, Some(&answers), Vec::new());
    assert_eq!((outcome.verdict, outcome.level), (EvalVerdict::Pass, EvalLevel::Improvement));
}

#[test]
fn a_consolidation_judges_the_cases_of_the_skills_it_folds_in_against_the_one_that_stays() {
    let skills = ["release".to_string(), "deploy".to_string()];
    let inventory = inventory();
    let folded = "---\nname: release\ndescription: Prepare a release: bump versions, write the changelog, tag; diagnose a failing deployment on the cluster\n---\n## Steps\n\nRun `forjen verify`.\n";
    let files = modify(folded);
    let removes = ["skills/deploy/SKILL.md".to_string()];
    let deploy =
        Suite::parse("schema = 1\nskill = \"deploy\"\n[[case]]\nid = \"d\"\nkind = \"trigger\"\nquery = \"deployment failing on the cluster\"\n")
            .unwrap()
            .0;
    let release =
        Suite::parse("schema = 1\nskill = \"release\"\n[[case]]\nid = \"r\"\nkind = \"trigger\"\nquery = \"write the changelog\"\n").unwrap().0;
    let subject = Subject { kind: ProposalKind::Consolidate, skills: &skills, files: &files, removes: &removes, inventory: &inventory };
    let outcome = evaluate(&subject, &[release.clone(), deploy.clone()], None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Pass, "{:?}", outcome.checks);
    assert_eq!(outcome.level, EvalLevel::NoRegression);
    // Folded in without its requests, the cases of the skill that left say so.
    let narrow = modify(&inventory[0].text);
    let subject = Subject { kind: ProposalKind::Consolidate, skills: &skills, files: &narrow, removes: &removes, inventory: &inventory };
    let outcome = evaluate(&subject, &[release, deploy], None, Vec::new());
    assert_eq!(outcome.verdict, EvalVerdict::Fail);
    assert!(outcome.checks.iter().any(|c| c.name == "trigger-cases:deploy" && c.verdict == EvalVerdict::Fail));
}

#[test]
fn the_router_follows_the_words_of_each_description() {
    let skills = inventory();
    assert_eq!(route::route("write the changelog", &skills).as_deref(), Some("release"));
    assert_eq!(route::route("cluster deployment broken", &skills).as_deref(), Some("deploy"));
    assert_eq!(route::route("make coffee", &skills), None);
}
