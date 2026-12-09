//! A suite of cases for one skill, written by a person and kept outside every pack: a proposal cannot
//! change the cases it is judged by. The rule checks are the ones SkillOpt-Sleep judges with locally
//! (`section_present`, `contains`, …), so the same cases can be handed to it.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub schema: u32,
    /// The skill the cases are about.
    pub skill: String,
    /// Who reviewed the cases. Cases nobody reviewed are not handed to an extension.
    #[serde(default)]
    pub reviewed_by: String,
    #[serde(default, rename = "case")]
    pub cases: Vec<Case>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CaseKind {
    /// The checks read the skill's own text.
    Document,
    /// A request, and whether it should lead to the skill: judged by the words of every description.
    Trigger,
    /// A request an agent answers with the skill; the checks read the answer.
    Replay,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Expect {
    #[default]
    Select,
    Avoid,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub id: String,
    pub kind: CaseKind,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub expect: Expect,
    /// `train`, `val` or `test`. Empty: decided by a stable hash of the id.
    #[serde(default)]
    pub split: String,
    #[serde(default, rename = "check")]
    pub checks: Vec<Check>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub op: String,
    #[serde(default)]
    pub arg: String,
    #[serde(default)]
    pub description: String,
}

/// The operations a check may use.
pub const OPS: &[&str] = &["section_present", "section_contains", "regex", "max_chars", "min_chars", "contains", "not_contains", "no_refusal"];
/// Operations a mere reformatting satisfies: a case made only of them proves little.
pub const SHAPE_OPS: &[&str] = &["section_present", "max_chars", "min_chars"];

impl Suite {
    /// Reads and checks a suite. Every mistake is an error: a suite that judges wrongly is worse than none.
    pub fn parse(text: &str) -> Result<(Suite, Vec<String>), String> {
        let suite: Suite = toml::from_str(text).map_err(|e| e.to_string())?;
        if suite.schema > forjen_contract::SCHEMA {
            return Err(format!("suite schema {} is newer than this FORJEN", suite.schema));
        }
        let mut warnings = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for case in &suite.cases {
            if !ids.insert(case.id.as_str()) {
                return Err(format!("case {:?} is declared twice", case.id));
            }
            if case.kind != CaseKind::Document && case.query.trim().is_empty() {
                return Err(format!("case {:?}: a {:?} case needs a query", case.id, case.kind));
            }
            if case.kind != CaseKind::Trigger && case.checks.is_empty() {
                return Err(format!("case {:?} has no check", case.id));
            }
            if !matches!(case.split.as_str(), "" | "train" | "val" | "test") {
                return Err(format!("case {:?}: split is train, val or test", case.id));
            }
            for check in &case.checks {
                if !OPS.contains(&check.op.as_str()) {
                    return Err(format!("case {:?}: unknown op {:?} (known: {})", case.id, check.op, OPS.join(", ")));
                }
                super::judge::validate(check).map_err(|why| format!("case {:?}: {why}", case.id))?;
            }
            if !case.checks.is_empty() && case.checks.iter().all(|c| SHAPE_OPS.contains(&c.op.as_str())) {
                warnings.push(format!("case {:?} only checks the shape of the text: a reformatting passes it", case.id));
            }
        }
        Ok((suite, warnings))
    }

    /// The split of a case: its own, or a stable hash of its id (one in five is held out for `test`).
    pub fn split(case: &Case) -> &'static str {
        match case.split.as_str() {
            "train" => "train",
            "val" => "val",
            "test" => "test",
            _ => match crate::collect::digest(&case.id).as_bytes()[0] % 5 {
                0 => "test",
                1 | 2 => "val",
                _ => "train",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suite_with_a_mistake_is_refused() {
        let base = "schema = 1\nskill = \"x\"\n";
        let refused = [
            "[[case]]\nid = \"a\"\nkind = \"document\"\n",
            "[[case]]\nid = \"a\"\nkind = \"replay\"\n[[case.check]]\nop = \"contains\"\narg = \"x\"\n",
            "[[case]]\nid = \"a\"\nkind = \"document\"\n[[case.check]]\nop = \"judge_by_llm\"\n",
            "[[case]]\nid = \"a\"\nkind = \"document\"\n[[case.check]]\nop = \"max_chars\"\narg = \"many\"\n",
            "[[case]]\nid = \"a\"\nkind = \"trigger\"\nquery = \"q\"\n[[case]]\nid = \"a\"\nkind = \"trigger\"\nquery = \"q\"\n",
        ];
        for body in refused {
            assert!(Suite::parse(&format!("{base}{body}")).is_err(), "{body}");
        }
    }

    #[test]
    fn a_case_that_only_checks_shape_is_said() {
        let text = "schema = 1\nskill = \"x\"\n[[case]]\nid = \"a\"\nkind = \"document\"\n[[case.check]]\nop = \"max_chars\"\narg = \"4000\"\n";
        let (_, warnings) = Suite::parse(text).unwrap();
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn the_split_of_a_case_is_stable() {
        let case = Case {
            id: "deploy-1".into(),
            kind: CaseKind::Trigger,
            query: "q".into(),
            expect: Expect::Select,
            split: String::new(),
            checks: Vec::new(),
        };
        assert_eq!(Suite::split(&case), Suite::split(&case.clone()));
        assert_eq!(Suite::split(&Case { split: "test".into(), ..case }), "test");
    }
}
