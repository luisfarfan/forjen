//! One repository's inventory, composed from what FORJEN already reads: the stacks and their commands
//! (`forjen_static::discover`), the tasks and the CI (`pipeline discover`), plus the workspaces, compose
//! services and policy files a repository declares. Every file read is hashed into `sources`. Nothing is
//! run, no link is followed, sizes and counts are bounded.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use forjen_contract::inventory::{Ci, PackageManager, RepoInventory, Service, Source, StackFound, Workspace};
use forjen_contract::pack::StackDef;
use forjen_static::safe;

use super::tools;

/// How many path segments deep a file is listed, and how many are listed: markers sit at most three
/// directories down (as `forjen check` reads them), and what decides their commands one or two below.
const MAX_SEGMENTS: usize = 5;
const MAX_LISTED: usize = 20_000;
/// Directories that hold dependencies or build output.
const NOT_PROJECTS: &[&str] = &["node_modules", "target", "vendor", "dist", "build", "__pycache__", ".venv", "venv"];
/// Files whose presence is a policy of the repository.
const POLICIES: &[&str] =
    &["forjen.toml", "forjen.lock", "harness.toml", "CODEOWNERS", ".github/CODEOWNERS", ".gitlab/CODEOWNERS", "docs/CODEOWNERS"];

/// Reads files of one repository as untrusted text and remembers the hash of each.
pub struct Reader<'a> {
    root: &'a Path,
    seen: RefCell<BTreeMap<String, String>>,
}

impl<'a> Reader<'a> {
    pub fn new(root: &'a Path) -> Self {
        Reader { root, seen: RefCell::new(BTreeMap::new()) }
    }

    pub fn read(&self, path: &str) -> Option<String> {
        let text = safe::read_text(self.root, path, safe::MAX_FILE_BYTES)?;
        self.seen.borrow_mut().insert(path.to_string(), forjen_static::packs::sha256_hex(text.as_bytes()));
        Some(text)
    }

    /// The hash of a file, reading it when it was not read yet.
    fn hashed(&self, path: &str) -> Option<Source> {
        self.read(path)?;
        let sha256 = self.seen.borrow().get(path).cloned()?;
        Some(Source { path: path.to_string(), sha256 })
    }

    fn sources(&self) -> Vec<Source> {
        self.seen.borrow().iter().map(|(path, sha256)| Source { path: path.clone(), sha256: sha256.clone() }).collect()
    }
}

/// The inventory of the repository at `dir`, its digest made.
pub fn inventory(dir: &Path, id: &str, stacks: &[StackDef]) -> Result<RepoInventory, String> {
    let reader = Reader::new(dir);
    let (paths, truncated) = listing(dir);
    let read = |path: &str| reader.read(path);
    let skip = |path: &str| path.split('/').any(|s| NOT_PROJECTS.contains(&s));
    let found =
        forjen_static::discover::discover(&forjen_static::discover::Input { paths: &paths, read: &read, stacks, languages: &[], skip: &skip })?;
    let pipelines = forjen_static::pipeline::discover(&[dir]).into_iter().next().unwrap_or_default();
    let known = tools::Known::new(stacks)?;
    let native = super::native::Native::read(&reader, &paths);
    let prefix = script_prefix(stacks, &found.stacks, &paths);
    let tasks = tools::tasks(&pipelines.tasks, &known, &native, &prefix);
    let suites = tools::suites(&tasks, &found.proposals, &known);
    for file in pipelines.tasks.iter().map(|t| t.file.as_str()).collect::<BTreeSet<_>>() {
        reader.hashed(file);
    }
    for action in &pipelines.actions {
        let _ = reader.hashed(&format!("{}/action.yml", action.path)).or_else(|| reader.hashed(&format!("{}/action.yaml", action.path)));
    }
    let ci = Ci {
        systems: pipelines.systems.clone(),
        pipelines: pipelines.pipelines.iter().filter_map(|p| reader.hashed(&p.file)).collect::<BTreeSet<_>>().into_iter().collect(),
        verifying_jobs: pipelines.summary.verifying_jobs,
        deploying_jobs: pipelines.summary.deploying_jobs,
        unknown: pipelines.summary.unknown,
    };
    let mut inventory = RepoInventory {
        schema: forjen_contract::SCHEMA,
        id: id.to_string(),
        digest: String::new(),
        stacks: found.stacks.iter().map(|s| StackFound { name: s.name.clone(), markers: s.evidence.clone() }).collect(),
        package_managers: package_managers(stacks, &found.stacks, &found.lockfiles),
        workspaces: workspaces(&reader),
        tasks,
        suites,
        ci,
        services: services(&reader, dir, &pipelines),
        policies: POLICIES.iter().filter_map(|p| reader.hashed(p)).collect(),
        sources: Vec::new(),
        truncated,
    };
    inventory.sources = reader.sources();
    inventory.digest = digest(&inventory);
    Ok(inventory)
}

/// sha256 of the document as compact JSON with an empty digest.
pub fn digest(inventory: &RepoInventory) -> String {
    let mut bare = inventory.clone();
    bare.digest.clear();
    forjen_static::packs::sha256_hex(serde_json::to_string(&bare).expect("an inventory always serializes").as_bytes())
}

/// The files of the repository, a bounded number of directories down, sorted, and whether there were more
/// than are listed. Each directory is read in name order, so which files a bound keeps depends on the
/// files alone, never on the order a file system returns them. Hidden directories, dependencies and build
/// output are not entered; links are not followed.
fn listing(root: &Path) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut pending = vec![(String::new(), 1usize)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(if dir.is_empty() { root.to_path_buf() } else { root.join(&dir) }) else {
            continue;
        };
        let mut entries: Vec<(String, std::fs::FileType)> =
            entries.flatten().filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.file_type().ok()?))).collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut dirs = Vec::new();
        for (name, kind) in entries {
            let rel = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if kind.is_file() {
                if out.len() == MAX_LISTED {
                    return (sorted(out), true);
                }
                out.push(rel);
            } else if kind.is_dir() && depth < MAX_SEGMENTS && !name.starts_with('.') && !NOT_PROJECTS.contains(&name.as_str()) {
                dirs.push((rel, depth + 1));
            }
        }
        pending.extend(dirs.into_iter().rev());
    }
    (sorted(out), false)
}

fn sorted(mut paths: Vec<String>) -> Vec<String> {
    paths.sort();
    paths
}

/// What starts a script of `package.json` at the root: the scripts launcher of the runner whose lockfile
/// is there, as the stack declares it.
fn script_prefix(stacks: &[StackDef], found: &[forjen_contract::report::DetectedStack], paths: &[String]) -> String {
    let detected = |s: &&StackDef| found.iter().any(|f| f.name == s.name);
    let Some(stack) = stacks.iter().filter(detected).find(|s| s.markers.iter().any(|m| m == "package.json")) else {
        return "npm run ".into();
    };
    let present = |file: &str| paths.iter().any(|p| p == file);
    let runner = stack.runners.iter().find(|r| !r.when.is_empty() && present(&r.when)).or_else(|| stack.runners.iter().find(|r| r.when.is_empty()));
    runner.map(|r| r.scripts.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "npm run ".into())
}

/// A package manager for each lockfile present that a detected stack names: the runner whose `when` it
/// is, or the stack's fallback runner for a lockfile no runner names.
fn package_managers(stacks: &[StackDef], found: &[forjen_contract::report::DetectedStack], lockfiles: &[String]) -> Vec<PackageManager> {
    let mut out = BTreeSet::new();
    for path in lockfiles {
        let base = path.rsplit('/').next().unwrap_or(path);
        for stack in stacks.iter().filter(|s| found.iter().any(|f| f.name == s.name) && s.lockfiles.iter().any(|l| l == base)) {
            let named = stack.runners.iter().find(|r| r.when == base);
            let runner =
                named.or_else(|| (!stack.runners.iter().any(|r| r.when == base)).then(|| stack.runners.iter().find(|r| r.when.is_empty())).flatten());
            let launcher = runner.map(|r| if r.scripts.trim().is_empty() { r.exec.as_str() } else { r.scripts.as_str() }).unwrap_or_default();
            let name = launcher.split_whitespace().next().unwrap_or(&stack.name).to_string();
            out.insert(PackageManager { name, stack: stack.name.clone(), lockfile: path.clone() });
        }
    }
    out.into_iter().collect()
}

/// The members of a monorepo as its root declares them, globs as written.
fn workspaces(reader: &Reader<'_>) -> Vec<Workspace> {
    let mut out = Vec::new();
    let strings = |value: Option<&serde_json::Value>| -> Vec<String> {
        value.and_then(|v| v.as_array()).map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    if let Some(json) = reader.read("package.json").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        let declared = json.get("workspaces");
        let members = match declared {
            Some(serde_json::Value::Object(o)) => strings(o.get("packages")),
            other => strings(other),
        };
        push(&mut out, "npm", "package.json", members);
    }
    if let Some(yaml) = reader.read("pnpm-workspace.yaml").and_then(|t| forjen_static::yaml::parse(&t).ok()) {
        push(&mut out, "pnpm", "pnpm-workspace.yaml", strings(yaml.get("packages")));
    }
    let toml_members = |file: &str, path: &[&str]| -> Vec<String> {
        let Some(table) = reader.read(file).and_then(|t| toml::from_str::<toml::Value>(&t).ok()) else {
            return Vec::new();
        };
        let found = path.iter().try_fold(&table, |at, key| at.get(key));
        found.and_then(|v| v.as_array()).map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    push(&mut out, "cargo", "Cargo.toml", toml_members("Cargo.toml", &["workspace", "members"]));
    push(&mut out, "uv", "pyproject.toml", toml_members("pyproject.toml", &["tool", "uv", "workspace", "members"]));
    out
}

fn push(out: &mut Vec<Workspace>, tool: &str, file: &str, mut members: Vec<String>) {
    if !members.is_empty() {
        members.truncate(500);
        out.push(Workspace { tool: tool.into(), file: file.into(), members });
    }
}

/// The services of the compose files at the root, and of the CI jobs.
fn services(reader: &Reader<'_>, dir: &Path, pipelines: &forjen_contract::pipeline::RepoPipelines) -> Vec<Service> {
    let mut out = BTreeSet::new();
    let compose =
        |name: &str| (name.starts_with("docker-compose") || name.starts_with("compose")) && (name.ends_with(".yml") || name.ends_with(".yaml"));
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| compose(name))
        .collect();
    files.sort();
    for file in files.iter().take(20) {
        let Some(yaml) = reader.read(file).and_then(|t| forjen_static::yaml::parse(&t).ok()) else {
            continue;
        };
        for (name, def) in yaml.get("services").and_then(|s| s.as_object()).into_iter().flatten() {
            let image = def.get("image").and_then(|i| i.as_str()).unwrap_or_default().to_string();
            out.insert(Service { name: name.clone(), image, file: file.clone() });
        }
    }
    for pipeline in &pipelines.pipelines {
        for service in pipeline.jobs.iter().flat_map(|j| &j.services) {
            out.insert(Service { name: service.clone(), image: String::new(), file: pipeline.file.clone() });
        }
    }
    out.into_iter().collect()
}
