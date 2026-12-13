//! What a working tree's own reflog (`logs/HEAD`) says was made in it. The commit a tree was created at
//! is where it started, not something it produced; a checkout, a reset or a fast-forward produce nothing.

/// A commit made in a working tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub commit: String,
    pub at: f64,
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reflog {
    /// The commit the tree was first at; empty when git kept no reflog of it.
    pub start: String,
    /// Oldest first. A commit later amended or rebased is still here: which of them the tree holds now is
    /// git's to say.
    pub made: Vec<Made>,
    /// When the last entry was written, whatever it was.
    pub last: Option<f64>,
}

/// The operations that write a commit of their own.
const MAKES: &[&str] = &["commit", "cherry-pick", "revert", "am"];
/// The steps of a rebase that write one, whoever ran it (`rebase`, `pull --rebase`…).
const STEPS: &[&str] = &["(pick)", "(reword)", "(edit)", "(squash)", "(fixup)", "(continue)"];

fn makes(operation: &str, rest: &str) -> bool {
    let operation = operation.trim();
    let rebase = ["rebase", "pull"].iter().any(|by| operation.starts_with(by)) && STEPS.iter().any(|step| operation.ends_with(step));
    // `cherry-pick --ff` and a merge that only moves the branch write nothing of their own.
    let moved = rest.eq_ignore_ascii_case("fast-forward") || rest.contains("Fast-forward");
    (MAKES.contains(&operation) || operation.starts_with("commit (") || operation.starts_with("merge ") || rebase) && !moved
}

/// `<old> <new> <name> <email> <seconds> <zone>\t<operation>: <subject>`, the oldest first.
pub fn read(text: &str) -> Reflog {
    let mut out = Reflog::default();
    for line in text.lines() {
        let (head, message) = line.split_once('\t').unwrap_or((line, ""));
        let mut ids = head.splitn(3, ' ');
        let (Some(_), Some(new)) = (ids.next(), ids.next()) else { continue };
        let Some(at) = head.rsplit(' ').nth(1).and_then(|seconds| seconds.parse::<f64>().ok()) else { continue };
        if !new.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if out.start.is_empty() {
            out.start = new.to_string();
        }
        out.last = Some(at);
        let (operation, subject) = message.split_once(": ").unwrap_or((message, ""));
        if makes(operation, subject) {
            out.made.push(Made { commit: new.to_string(), at, subject: subject.trim().to_string() });
        }
    }
    out
}
