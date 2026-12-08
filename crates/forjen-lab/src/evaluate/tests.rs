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
