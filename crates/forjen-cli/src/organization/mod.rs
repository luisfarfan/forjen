//! The organizational harness: what an organization's harness is made of, and finding it in a workspace.
//! Identity (`identity`), reading a workspace without running it (`discover`) and the class of each agent
//! file (`classify`), writing the files of a harness root (`scaffold`), adopting a legacy harness (`import`)
//! and deciding what clashes (`resolve`), and what each repository is made of (`inventory`).

use std::path::Path;

pub mod checkouts;
pub mod classify;
pub mod discover;
pub mod identity;
pub mod import;
pub mod inventory;
pub mod policy;
pub mod report;
pub mod resolve;
pub mod scaffold;
pub mod update;

/// `forjen harness discover ROOT`.
pub fn discover(root: &Path, shown: &str, json: bool) -> Result<i32, String> {
    let mut found = discover::run(root, shown)?;
    let activity = checkouts::Activity::read();
    let rein = checkouts::rein_changes(root, &found.repos);
    checkouts::fill(root, &mut found.repos, &activity, &rein);
    if json {
        print!("{}", discover::to_json(&found));
    } else {
        print!("{}", discover::to_text(&found));
    }
    Ok(discover::exit_code(&found))
}
