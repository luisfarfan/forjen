//! Changing `pack.toml` the way a person would: the version, and the `[skills.<name>]` tables of the
//! items a publication touches. Every other line stays as it was, comments included, and the result is
//! read back: if it does not say exactly what was meant, nothing is written.

use std::collections::BTreeMap;

use forjen_contract::pack::{Distribution, PackManifest};

fn header_of(line: &str) -> Option<&str> {
    let line = line.trim();
    (line.starts_with('[') && !line.starts_with("[[") && line.ends_with(']')).then(|| line[1..line.len() - 1].trim())
}

/// `[group.name]` or `[group."name"]`.
fn is_table_of(header: &str, group: &str, name: &str) -> bool {
    header == format!("{group}.{name}") || header == format!("{group}.\"{name}\"")
}

/// The manifest with these entries of `group` in place of the ones it had for the same names, added as
/// tables at its end, and the version given.
pub fn with_entries(text: &str, group: &str, entries: &BTreeMap<String, Distribution>, version: &str) -> Result<String, String> {
    let before: PackManifest = toml::from_str(text).map_err(|e| format!("pack.toml: {e}"))?;
    let mut out = String::new();
    let mut skipping = false;
    let mut versioned = false;
    let mut in_root = true;
    for line in text.split_inclusive('\n') {
        if let Some(header) = header_of(line) {
            in_root = false;
            skipping = entries.keys().any(|name| is_table_of(header, group, name));
        } else if line.trim_start().starts_with("[[") {
            in_root = false;
            skipping = false;
        }
        if skipping {
            continue;
        }
        let key = line.split('=').next().unwrap_or("").trim();
        if in_root && key == "version" && !versioned {
            out.push_str(&format!("version = {version:?}\n"));
            versioned = true;
            continue;
        }
        out.push_str(line);
    }
    for (name, entry) in entries {
        let body = toml::to_string(entry).map_err(|e| format!("pack.toml: {e}"))?;
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&format!("[{group}.{name}]\n{body}"));
    }
    let mut meant = before;
    meant.version = version.to_string();
    let table = match group {
        "skills" => &mut meant.skills,
        "rules" => &mut meant.rules,
        "commands" => &mut meant.commands,
        _ => return Err(format!("pack.toml has no group {group:?}")),
    };
    table.extend(entries.clone());
    let after: PackManifest = toml::from_str(&out).map_err(|e| format!("pack.toml after the change: {e}"))?;
    if after != meant {
        return Err(format!(
            "pack.toml writes its version or its [{group}] entries in a form FORJEN does not change in place: write `version = \"…\"` at the top and each entry as a [{group}.<name>] table, then publish again"
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use forjen_contract::pack::Status;

    use super::*;

    const MANIFEST: &str = "# The team's pack.\nname = \"eng\"\nversion = \"1.2.0\" # bumped by publications\nlicense = \"x\"\n\n[skills.keep]\nconsumers = [\"web\"] # stays\n\n[skills.old]\nconsumers = [\"_all\"]\nowner = \"platform\"\n\n[rules.style]\nconsumers = [\"_all\"]\n";

    #[test]
    fn only_the_entries_and_the_version_change() {
        let retired = Distribution { status: Status::Retired, owner: "platform".into(), ..Distribution::default() };
        let new = Distribution { consumers: vec!["backend".into()], ..Distribution::default() };
        let entries = BTreeMap::from([("old".to_string(), retired.clone()), ("fresh".to_string(), new.clone())]);
        let text = with_entries(MANIFEST, "skills", &entries, "1.3.0").unwrap();
        assert!(text.starts_with("# The team's pack.\nname = \"eng\"\nversion = \"1.3.0\"\n"), "{text}");
        assert!(text.contains("[skills.keep]\nconsumers = [\"web\"] # stays\n"), "comments of other entries stay: {text}");
        let manifest: PackManifest = toml::from_str(&text).unwrap();
        assert_eq!((manifest.skills["old"].clone(), manifest.skills["fresh"].clone()), (retired, new));
        assert_eq!(manifest.rules["style"].consumers, ["_all"]);
        assert_eq!(text.matches("[skills.old]").count(), 1);
    }

    #[test]
    fn a_form_it_cannot_change_in_place_is_refused() {
        let inline = "name = \"eng\"\nversion = \"1.0.0\"\nlicense = \"x\"\nskills = { old = { consumers = [\"web\"] } }\n";
        let entries = BTreeMap::from([("old".to_string(), Distribution { status: Status::Retired, ..Distribution::default() })]);
        assert!(with_entries(inline, "skills", &entries, "1.1.0").is_err());
    }
}
