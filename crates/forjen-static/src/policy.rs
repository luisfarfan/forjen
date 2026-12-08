//! The policy in force: a profile resolved against the language defaults of the packs.

use std::collections::HashMap;

use forjen_contract::profile::{Exception, Profile, Rule};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::analyze::Limits;
use crate::cache::Cache;
use crate::lang::{Lang, Languages};
use crate::packs::{self, PolicyDefaults};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Source,
    Test,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Source => "source",
            Kind::Test => "test",
        }
    }
}

pub struct Policy {
    pub profile: Profile,
    pub languages: Languages,
    pub defaults: PolicyDefaults,
    /// ISO date used to expire exceptions and quarantines.
    pub today: String,
    /// Where analyses are kept. Off unless the caller turns it on: judging is a pure function of its inputs.
    pub cache: Cache,
    include: Option<GlobSet>,
    exclude: GlobSet,
    always_excluded: GlobSet,
    loosening_files: GlobSet,
    tests: Option<GlobSet>,
    generated: GlobSet,
    language_tests: HashMap<String, GlobSet>,
}

pub fn globs(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern).literal_separator(true).build().map_err(|e| format!("glob {pattern:?}: {e}"))?;
        builder.add(glob);
    }
    builder.build().map_err(|e| e.to_string())
}

impl Policy {
    pub fn new(profile: Profile, today: &str) -> Result<Policy, String> {
        let core = packs::core();
        let defaults = core.policy_defaults()?.ok_or("the core pack has no policy.toml")?;
        let languages = Languages::compile(core.languages()?)?;
        let sources = &profile.sources;
        let mut language_tests = HashMap::new();
        for lang in languages.iter() {
            language_tests.insert(lang.def.name.clone(), globs(&lang.def.tests)?);
        }
        Ok(Policy {
            include: if sources.include.is_empty() { None } else { Some(globs(&sources.include)?) },
            exclude: globs(&sources.exclude)?,
            always_excluded: globs(&defaults.exclude)?,
            loosening_files: globs(&defaults.loosening.files)?,
            tests: if sources.tests.is_empty() { None } else { Some(globs(&sources.tests)?) },
            generated: globs(&sources.generated)?,
            language_tests,
            today: today.into(),
            cache: Cache::off(),
            profile,
            languages,
            defaults,
        })
    }

    /// The policy of a repository that declares nothing.
    pub fn default_for(today: &str) -> Policy {
        Policy::new(Profile { schema: forjen_contract::SCHEMA, ..Profile::default() }, today).expect("the default policy is valid")
    }

    pub fn language(&self, path: &str) -> Option<&Lang> {
        self.languages.for_path(path)
    }

    /// A file FORJEN can read structurally and that is not a dependency, build output or cache.
    pub fn candidate(&self, path: &str) -> bool {
        self.language(path).is_some() && !self.always_excluded.is_match(path)
    }

    /// A configuration file where a setting that loosens a tool may not gain matches.
    pub fn tool_configuration(&self, path: &str) -> bool {
        self.loosening_files.is_match(path) && !self.always_excluded.is_match(path)
    }

    /// Not inside a dependency, build output or cache directory.
    pub fn outside_dependencies(&self, path: &str) -> bool {
        !self.always_excluded.is_match(path)
    }

    /// A file the limits apply to.
    pub fn measured(&self, path: &str) -> bool {
        self.candidate(path)
            && self.include.as_ref().is_none_or(|set| set.is_match(path))
            && !self.exclude.is_match(path)
            && !self.generated.is_match(path)
    }

    pub fn kind(&self, path: &str) -> Kind {
        let is_test = match &self.tests {
            Some(set) => set.is_match(path),
            None => self.language(path).and_then(|l| self.language_tests.get(&l.def.name)).is_some_and(|set| set.is_match(path)),
        };
        if is_test { Kind::Test } else { Kind::Source }
    }

    pub fn limit(&self, lang: &str, kind: Kind, metric: &str) -> Option<f64> {
        let def = self.languages.by_name(lang)?;
        if def.def.not_applicable.iter().any(|m| m == metric) {
            return None;
        }
        let declared = self.profile.limits.get(lang).and_then(|l| l.get(kind.as_str())).and_then(|l| l.get(metric));
        declared.or_else(|| def.def.limits.get(kind.as_str()).and_then(|l| l.get(metric))).copied()
    }

    /// What the profile says about a rule; where it says nothing, the pack's default. A rule the profile
    /// declares takes its thresholds from the default when it names none.
    pub fn rule(&self, name: &str) -> Rule {
        let default = self.defaults.rules.get(name);
        match self.profile.rules.get(name) {
            None => default.cloned().unwrap_or_default(),
            Some(declared) => {
                let mut rule = declared.clone();
                if let Some(default) = default {
                    rule.min = rule.min.or(default.min);
                    rule.min_lines = rule.min_lines.or(default.min_lines);
                }
                rule
            }
        }
    }

    /// The exception in force for a finding, if any: same rule, matching path and entity, already added
    /// and not expired (one dated in the future would stretch its own life), and the value within its
    /// ceiling.
    pub fn exception(&self, rule: &str, path: &str, entity: &str, value: Option<f64>) -> Option<&Exception> {
        self.profile.exceptions.iter().find(|exception| {
            exception.rule == rule
                && exception.path == path
                && (exception.entity.is_empty() || exception.entity == entity)
                && exception.expires.as_str() >= self.today.as_str()
                && exception.added.as_str() <= self.today.as_str()
                && exception.max.is_none_or(|max| value.unwrap_or(0.0) <= max)
        })
    }

    pub fn analysis_limits(&self) -> Limits {
        Limits { window_min_lines: self.defaults.window_min_lines, window_min_nodes: self.defaults.window_min_nodes, ..Limits::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(text: &str) -> Policy {
        Policy::new(Profile::from_toml(text).unwrap(), "2026-06-01").unwrap()
    }

    #[test]
    fn defaults_measure_known_languages_outside_dependencies() {
        let p = Policy::default_for("2026-06-01");
        assert!(p.measured("src/app.py"));
        assert!(p.measured("web/src/main.ts"));
        assert!(!p.measured("node_modules/x/index.js"));
        assert!(!p.measured("README.md"));
        assert_eq!(p.kind("tests/test_app.py"), Kind::Test);
        assert_eq!(p.kind("src/app.spec.ts"), Kind::Test);
        assert_eq!(p.kind("src/app.py"), Kind::Source);
        assert_eq!(p.limit("python", Kind::Source, "cyclomatic"), Some(15.0));
        assert_eq!(p.limit("python", Kind::Test, "params"), None);
    }

    #[test]
    fn a_profile_overrides_scope_and_limits() {
        let p = policy(
            "schema = 1\n[sources]\ninclude = [\"src/**\"]\nexclude = [\"src/legacy/**\"]\ngenerated = [\"src/gen/**\"]\n[limits.python.source]\ncyclomatic = 10\n",
        );
        assert!(p.measured("src/a.py"));
        assert!(!p.measured("tools/a.py"));
        assert!(!p.measured("src/legacy/a.py"));
        assert!(!p.measured("src/gen/a.py"));
        assert_eq!(p.limit("python", Kind::Source, "cyclomatic"), Some(10.0));
        assert_eq!(p.limit("python", Kind::Source, "nesting"), Some(4.0));
    }

    #[test]
    fn diff_coverage_reports_until_declared_and_keeps_its_default_thresholds() {
        let undeclared = Policy::default_for("2026-06-01").rule("diff-coverage");
        assert!((undeclared.min, undeclared.min_lines, undeclared.blocking) == (Some(0.8), Some(10), false));
        let declared = policy("schema = 1\n[rules.diff-coverage]\nmin_lines = 20\n").rule("diff-coverage");
        assert!((declared.min, declared.min_lines, declared.blocking) == (Some(0.8), Some(20), true), "declaring the rule makes it block");
        let quiet = policy("schema = 1\n[rules.diff-coverage]\nblocking = false\n").rule("diff-coverage");
        assert!((quiet.min, quiet.min_lines, quiet.blocking) == (Some(0.8), Some(10), false));
        assert_eq!(Policy::default_for("2026-06-01").limit("python", Kind::Source, "crap"), Some(30.0));
        assert_eq!(Policy::default_for("2026-06-01").limit("rust", Kind::Source, "crap"), None);
    }

    #[test]
    fn exceptions_expire_and_have_a_ceiling() {
        let text = "schema = 1\n[[exception]]\nrule = \"cyclomatic\"\npath = \"src/a.py\"\nentity = \"run\"\nreason = \"state machine pending its planned redesign\"\nowner = \"o\"\nadded = \"2026-03-01\"\nexpires = \"2026-06-01\"\nmax = 30\n";
        let p = policy(text);
        assert!(p.exception("cyclomatic", "src/a.py", "run", Some(25.0)).is_some());
        assert!(p.exception("cyclomatic", "src/a.py", "run", Some(31.0)).is_none());
        assert!(p.exception("cyclomatic", "src/a.py", "other", Some(25.0)).is_none());
        assert!(p.exception("cognitive", "src/a.py", "run", Some(25.0)).is_none());
        let later = Policy::new(Profile::from_toml(text).unwrap(), "2026-06-02").unwrap();
        assert!(later.exception("cyclomatic", "src/a.py", "run", Some(25.0)).is_none());
    }
}
