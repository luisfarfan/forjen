//! Collectors: each reads the record one agent keeps of a session and returns it normalized. They read
//! text and return data: where the records are, and what a working directory's repository is called, is
//! the caller's business.

pub mod claude;
pub mod codex;
pub mod events;
pub mod rein;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use forjen_contract::lab::{Availability, CommandKind, ModelUse, Placement, Session, SkillRef, Step, Tokens};
use regex::Regex;
use sha2::{Digest, Sha256};

use crate::shape;

/// What a collector needs from outside: names, never paths it would have to read.
pub struct Context<'a> {
    /// The repository a working directory belongs to (its directory name), or empty.
    pub repo_of: &'a dyn Fn(&str) -> String,
    /// Steps kept per session; the counts go on beyond it.
    pub max_steps: usize,
    /// The skills an agent (the collector's source, the second argument) could use in a working
    /// directory (the first) during a session (the third, its id as the agent gives it), when that was
    /// looked at, and how it is known.
    pub available: &'a dyn Fn(&str, &str, &str) -> Option<Available>,
    /// Where a session belongs once it is read, when the working directory alone may not say (it may be
    /// gone): the repository, its identity and how that is known. `None` keeps what `repo_of` said.
    pub place: &'a dyn Fn(&Where) -> Option<Placed>,
}

/// What a collector saw of where a session worked. Held only while the session is read: the directory
/// and the branch are never kept, only digests of them.
pub struct Where<'a> {
    /// The lab's name for the session (`claude-code:<id>`).
    pub session: &'a str,
    pub cwd: &'a str,
    pub branch: &'a str,
    /// Unix seconds of its first record.
    pub started: f64,
    /// Unix seconds of its last record.
    pub ended: f64,
}

/// Where a session belongs, as the lab worked it out.
pub struct Placed {
    pub repo: String,
    pub identity: String,
    /// `None` when it was read from the working directory as it is.
    pub placement: Option<Placement>,
}

/// How far from a session's end what was available may have been looked at and still say what the
/// session had. Read later, a skill may have changed or come since: the reading is not kept.
pub const AVAILABILITY_FRESH: f64 = 2.0 * 86_400.0;

/// The skills available in a working directory, when they were looked at, and how that is known.
pub type Available = (Vec<SkillRef>, f64, Availability);

impl Context<'_> {
    pub fn plain() -> Context<'static> {
        Context {
            repo_of: &|cwd: &str| cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string(),
            max_steps: 4000,
            available: &|_, _, _| None,
            place: &|_| None,
        }
    }
}

/// A digest that names a thing without revealing it (a working directory).
pub fn digest(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// A ticket the branch names, as most trackers write it (`ABC-123`).
pub fn task_of(branch: &str) -> String {
    static TICKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[/_-])([a-z][a-z0-9]{1,9}-\d{1,7})(?:$|[/_-])").expect("fixed pattern"));
    // Words branches are made of are not trackers' keys.
    const WORDS: &[&str] = &["fix", "feat", "chore", "docs", "test", "hotfix", "release", "build", "ci", "perf", "wip", "pr", "v", "rc"];
    TICKET
        .captures_iter(branch)
        .map(|c| c[1].to_string())
        .find(|ticket| !WORDS.contains(&ticket.split('-').next().unwrap_or("").to_ascii_lowercase().as_str()))
        .map(|ticket| ticket.to_ascii_uppercase())
        .unwrap_or_default()
}

/// What the text a failed command printed shows about how it ended. The text itself is never kept. A
/// kill (SIGKILL, 137) is not taken for a lack of memory: only words about memory say that.
pub fn signals(output: &str) -> Vec<String> {
    static OOM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)out of memory|oomkilled|oom-kill|memory allocation of \d+ bytes failed|cannot allocate memory").expect("fixed pattern")
    });
    static TIMEOUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)timed out|timeout after|deadline exceeded|exit (?:code|status):? 124\b").expect("fixed pattern"));
    static KILLED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bkilled\b|terminated by signal|signal: 9|sigkill|exit (?:code|status):? (?:137|143)\b").expect("fixed pattern")
    });
    let mut out = Vec::new();
    let head: String = output.chars().take(64 * 1024).collect();
    if OOM.is_match(&head) {
        out.push("oom".to_string());
    } else if KILLED.is_match(&head) {
        out.push("killed".to_string());
    }
    if TIMEOUT.is_match(&head) {
        out.push("timeout".to_string());
    }
    out
}

/// Programs that only filter the text another prints: a chain's time and outcome are never theirs.
const FILTERS: &[&str] =
    &["head", "tail", "grep", "rg", "cut", "sed", "awk", "wc", "sort", "uniq", "tr", "jq", "tee", "column", "less", "xargs", "cat", "nl", "fold"];

/// A session kept before only known words were, as it is kept now (see [`shape::cleaned`]).
pub fn cleaned(mut session: Session) -> Session {
    for step in &mut session.steps {
        if let Step::Command { shape, kind, .. } = step
            && let Some(clean) = shape::cleaned(shape, *kind)
        {
            (*shape, *kind) = clean;
        }
    }
    session
}

/// A session being read: what every collector keeps track of the same way.
#[derive(Default)]
pub struct Builder {
    pub session: Session,
    models: BTreeMap<String, ModelUse>,
    /// Calls waiting for their result: id → (when, tool, index of the last step it produced).
    calls: BTreeMap<String, (f64, String, Option<usize>)>,
    max_steps: usize,
    /// Where the session worked, kept to look up what it had available.
    cwd: String,
    /// The branch it worked on, kept only to work out where it belongs.
    branch: String,
}

impl Builder {
    pub fn new(source: &str, max_steps: usize) -> Builder {
        let session = Session { schema: forjen_contract::SCHEMA, source: source.into(), started: f64::MAX, ..Session::default() };
        Builder { session, max_steps, ..Builder::default() }
    }

    pub fn seen(&mut self, at: Option<f64>) {
        if let Some(at) = at {
            self.session.started = self.session.started.min(at);
            self.session.ended = self.session.ended.max(at);
        }
    }

    pub fn place(&mut self, cwd: &str, ctx: &Context) {
        if self.session.worktree.is_empty() && !cwd.is_empty() {
            self.session.worktree = digest(cwd);
            self.session.repo = (ctx.repo_of)(cwd);
            self.cwd = cwd.to_string();
        }
    }

    pub fn branch(&mut self, branch: &str) {
        if !branch.is_empty() && branch != "HEAD" {
            // Branch names carry people's names and what they work on: kept as a digest, which still
            // tells sessions on one branch apart from the rest.
            self.session.branch = digest(branch);
            self.session.task = task_of(branch);
            branch.clone_into(&mut self.branch);
        }
    }

    pub fn reply(&mut self, model: &str, tokens: Tokens) {
        if model.is_empty() || model.starts_with('<') {
            return;
        }
        let entry = self.models.entry(model.to_string()).or_insert_with(|| ModelUse { model: model.to_string(), ..ModelUse::default() });
        entry.turns += 1;
        entry.tokens.add(&tokens);
    }

    fn push(&mut self, step: Step) -> Option<usize> {
        if self.session.steps.len() >= self.max_steps {
            self.session.truncated = true;
            return None;
        }
        self.session.steps.push(step);
        Some(self.session.steps.len() - 1)
    }

    /// A tool call: counted, and turned into the steps its kind produces.
    pub fn call(&mut self, id: &str, tool: &str, at: f64, steps: Vec<Step>) {
        self.session.tools.entry(tool.to_string()).or_default().calls += 1;
        // The result of a chain answers for its verification when it has one: that is what usually fails.
        // Else for its last command that is not a filter of text: in `x | tail`, the time is x's.
        let (mut last, mut verify, mut work) = (None, None, None);
        for step in steps {
            let verifying = matches!(&step, Step::Command { kind, .. } if verifies(*kind));
            let filter = matches!(&step, Step::Command { shape, .. } if FILTERS.contains(&shape.as_str()));
            let index = self.push(step);
            last = index.or(last);
            if verifying {
                verify = index.or(verify);
            }
            if !filter {
                work = index.or(work);
            }
        }
        let last = verify.or(work).or(last);
        if !id.is_empty() {
            self.calls.insert(id.to_string(), (at, tool.to_string(), last));
        }
    }

    /// The result of a call: how long it took, whether it failed, what its output showed.
    pub fn result(&mut self, id: &str, at: Option<f64>, error: bool, output: &str) {
        let Some((started, tool, step)) = self.calls.remove(id) else { return };
        let seconds = at.map(|at| (at - started).max(0.0));
        let stat = self.session.tools.entry(tool.clone()).or_default();
        stat.seconds += seconds.unwrap_or(0.0);
        if error {
            stat.errors += 1;
        }
        match step.and_then(|i| self.session.steps.get_mut(i)) {
            Some(Step::Command { seconds: s, failed, signals: found, .. }) => {
                *s = seconds;
                *failed = Some(error);
                // What a command that succeeded printed is what it read, not how it ended.
                *found = if error { signals(output) } else { Vec::new() };
            }
            _ if error => {
                self.push(Step::ToolError { at: at.unwrap_or(started), tool });
            }
            _ => {}
        }
    }

    pub fn finish(mut self, id: &str, ctx: &Context) -> Option<Session> {
        if id.is_empty() || self.session.started == f64::MAX {
            return None;
        }
        self.session.id = format!("{}:{id}", self.session.source);
        let seen =
            Where { session: &self.session.id, cwd: &self.cwd, branch: &self.branch, started: self.session.started, ended: self.session.ended };
        if let Some(placed) = (ctx.place)(&seen) {
            self.session.repo = placed.repo;
            self.session.identity = placed.identity;
            self.session.placement = placed.placement;
        }
        self.session.models = self.models.into_values().collect();
        // What was recorded when the session started is what it had. A reading taken when it was read is
        // kept only near the session's end: later it says what is there now, not what the session had or
        // which version it invoked.
        if !self.cwd.is_empty()
            && let Some((skills, at, how)) = (ctx.available)(&self.cwd, &self.session.source, id)
            && (how == Availability::Observed || (at - self.session.ended).abs() <= AVAILABILITY_FRESH)
        {
            self.session.available = skills;
            self.session.available_at = Some(at);
            self.session.availability = Some(how);
        }
        // An invocation names a skill; what was available says which version it was.
        let available = &self.session.available;
        for step in &mut self.session.steps {
            if let Step::Skill { name, version, .. } = step
                && version.is_empty()
                && let Some(found) = available.iter().find(|s| s.name == name.rsplit(':').next().unwrap_or(name))
            {
                version.clone_from(&found.digest);
            }
        }
        Some(self.session)
    }
}

/// The steps a shell command line produces: one per command it chains, and the skill it reads if any.
pub fn command_steps(line: &str, at: f64) -> Vec<Step> {
    let mut steps: Vec<Step> = shape::shapes(line)
        .into_iter()
        .map(|(shape, kind)| Step::Command { at, shape, kind, seconds: None, failed: None, signals: Vec::new() })
        .collect();
    if let Some(name) = shape::skill_read(line) {
        steps.insert(0, Step::Skill { at, name, version: String::new() });
    }
    steps
}

/// True for the kinds of commands that verify, for the analyses that follow verification.
pub fn verifies(kind: CommandKind) -> bool {
    kind == CommandKind::Verify
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_names_its_ticket() {
        assert_eq!(task_of("feat/prx-123-login"), "PRX-123");
        assert_eq!(task_of("someone/ABC-9"), "ABC-9");
        assert_eq!(task_of("main"), "");
        assert_eq!(task_of("release-2026"), "");
        assert_eq!(task_of("fix-2-things/abc-12"), "ABC-12");
    }

    #[test]
    fn reads_how_a_command_ended_without_keeping_its_output() {
        assert_eq!(signals("error: process didn't exit successfully (signal: 9, SIGKILL)"), ["killed"]);
        assert_eq!(signals("fatal: Out of memory, malloc failed"), ["oom"]);
        assert_eq!(signals("Command timed out after 2m"), ["timeout"]);
        assert_eq!(signals("Killed"), ["killed"]);
        assert!(signals("test result: ok. 12 passed").is_empty());
    }

    #[test]
    fn a_result_fills_in_the_command_it_answers() {
        let mut builder = Builder::new("t", 10);
        builder.seen(Some(10.0));
        builder.call("c1", "Bash", 10.0, command_steps("cargo test && git status", 10.0));
        builder.result("c1", Some(25.0), true, "exit code 137");
        builder.call("c2", "Read", 26.0, Vec::new());
        builder.result("c2", Some(26.5), true, "no such file");
        let session = builder.finish("x", &Context::plain()).unwrap();
        assert_eq!(session.id, "t:x");
        let Step::Command { shape, failed, seconds, signals, .. } = &session.steps[0] else { panic!() };
        assert_eq!((shape.as_str(), *failed, *seconds, signals.as_slice()), ("cargo test", Some(true), Some(15.0), &["killed".to_string()][..]));
        assert!(matches!(&session.steps[2], Step::ToolError { tool, .. } if tool == "Read"));
        assert_eq!(session.tools["Read"].errors, 1);
    }

    #[test]
    fn a_chain_answers_for_its_work_and_a_success_for_nothing_it_printed() {
        let mut builder = Builder::new("t", 10);
        builder.seen(Some(0.0));
        builder.call("c1", "Bash", 0.0, command_steps("docker build . 2>&1 | grep -v Step | tail -5", 0.0));
        builder.result("c1", Some(600.0), false, "the last build was OOMKilled: out of memory");
        let session = builder.finish("x", &Context::plain()).unwrap();
        let timed: Vec<(&str, Option<f64>, usize)> = session
            .steps
            .iter()
            .filter_map(
                |s| if let Step::Command { shape, seconds, signals, .. } = s { Some((shape.as_str(), *seconds, signals.len())) } else { None },
            )
            .collect();
        assert_eq!(timed, [("docker build", Some(600.0), 0), ("grep", None, 0), ("tail", None, 0)]);
    }

    #[test]
    fn steps_beyond_the_limit_are_counted_not_kept() {
        let mut builder = Builder::new("t", 1);
        builder.seen(Some(1.0));
        builder.call("", "Edit", 1.0, vec![Step::Edit { at: 1.0 }]);
        builder.call("", "Edit", 2.0, vec![Step::Edit { at: 2.0 }]);
        let session = builder.finish("x", &Context::plain()).unwrap();
        assert_eq!((session.steps.len(), session.truncated, session.tools["Edit"].calls), (1, true, 2));
    }
}
