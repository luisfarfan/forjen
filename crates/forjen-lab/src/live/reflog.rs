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
const MAKES: &[&str] =
    &["commit", "cherry-pick", "revert", "rebase (pick)", "rebase (reword)", "rebase (squash)", "rebase (fixup)", "rebase (continue)", "am"];

fn makes(operation: &str, rest: &str) -> bool {
    let operation = operation.trim_start_matches("rebase -i ").trim();
    MAKES.contains(&operation) || operation.starts_with("commit (") || (operation.starts_with("merge ") && !rest.contains("Fast-forward"))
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
