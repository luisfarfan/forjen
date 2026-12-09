//! The organizational harness: what an organization's harness is made of, and finding it in a workspace.
//! Identity (`identity`), reading a workspace without running it (`discover`) and the class of each agent
//! file (`classify`), and writing the files of a harness root (`scaffold`).

use std::path::Path;

pub mod classify;
pub mod discover;
pub mod identity;
pub mod scaffold;

/// `forjen harness discover ROOT`.
pub fn discover(root: &Path, shown: &str, json: bool) -> Result<i32, String> {
    let found = discover::run(root, shown)?;
    if json {
        print!("{}", discover::to_json(&found));
    } else {
        print!("{}", discover::to_text(&found));
    }
    Ok(discover::exit_code(&found))
}
