//! What a repository's own manifests declare, read before any stack (Native First): the dependencies and
//! tools a manifest names, and the executables the repository builds itself. A stack of a pack recognizes
//! a tool and says what kind of command it is; a manifest says the repository depends on it. Only files
//! are read: nothing is installed, resolved or run, so the same tree gives the same answer on every
//! machine (whether a tool is installed is `forjen tools check`'s question, not the inventory's).

use std::collections::{BTreeMap, BTreeSet};

use super::build::Reader;

/// How many manifests of one kind are read: members of a large monorepo beyond it are not.
const MAX_MANIFESTS: usize = 200;

#[derive(Default)]
pub struct Native {
    /// Each declared name (normalized), with the manifest that declares it.
    declared: BTreeMap<String, String>,
    /// The executables the repository builds (pyproject `[project.scripts]`, package.json `bin`).
    own: BTreeSet<String>,
    /// The importable top-level modules of the repository and of its declared Python dependencies.
    modules: BTreeSet<String>,
}

/// A name as package managers compare it: case and `_`/`.`/`-` ignored (PEP 503).
pub fn normalized(name: &str) -> String {
    name.to_ascii_lowercase().replace(['_', '.'], "-")
}

impl Native {
    pub fn read(reader: &Reader<'_>, paths: &[String]) -> Native {
        let mut native = Native::default();
        let named = |file: &'static str| paths.iter().filter(move |p| p.rsplit('/').next() == Some(file)).take(MAX_MANIFESTS);
        for path in named("package.json") {
            if let Some(json) = reader.read(path).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
                native.package_json(path, &json);
            }
        }
        for path in named("pyproject.toml") {
            if let Some(toml) = reader.read(path).and_then(|t| toml::from_str::<toml::Value>(&t).ok()) {
                native.pyproject(path, &toml);
            }
        }
        for path in paths.iter().filter(|p| requirements(p)).take(MAX_MANIFESTS) {
            native.requirements(path, &reader.read(path).unwrap_or_default());
        }
        native.machine_tools(reader);
        for path in paths.iter().filter(|p| p.ends_with("/__init__.py")) {
            native.package(path);
        }
        native
    }

    /// A pip requirements file: each requirement is a declared program and an importable module.
    fn requirements(&mut self, path: &str, text: &str) {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', '-'])) {
            let name: String = line.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
            self.modules.insert(normalized(&name));
            self.declare(&name, path);
        }
    }

    /// The tools a repository pins for the machine: mise.toml `[tools]` and `.tool-versions`.
    fn machine_tools(&mut self, reader: &Reader<'_>) {
        for path in ["mise.toml", ".mise.toml", "mise/config.toml", ".config/mise.toml"] {
            let tools = reader.read(path).and_then(|t| toml::from_str::<toml::Value>(&t).ok());
            for key in tools.as_ref().and_then(|t| t.get("tools")).and_then(|t| t.as_table()).into_iter().flat_map(|t| t.keys()) {
                // `aqua:aws/aws-cli`, `npm:@angular/cli`, `cargo:cargo-nextest`: the tool's own name is last.
                self.declare(key.rsplit([':', '/']).next().unwrap_or(key), path);
            }
        }
        for line in reader.read(".tool-versions").unwrap_or_default().lines() {
            if let Some(name) = line.split_whitespace().next().filter(|w| !w.starts_with('#')) {
                self.declare(name, ".tool-versions");
            }
        }
    }

    /// A package of the repository (`tests/`, `src/app/`): `python -m tests.x` runs its own code.
    fn package(&mut self, init: &str) {
        let dir = init.trim_end_matches("/__init__.py");
        let top = dir.strip_prefix("src/").unwrap_or(dir);
        if !top.contains('/') {
            self.modules.insert(normalized(top));
        }
    }
}

/// A pip requirements file: `requirements.txt`, `requirements-dev.txt`, `requirements/test.txt`.
fn requirements(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.ends_with(".txt") && (base.starts_with("requirements") || path.split('/').rev().nth(1) == Some("requirements"))
}

impl Native {
    fn declare(&mut self, name: &str, file: &str) {
        if !name.is_empty() {
            self.declared.entry(normalized(name)).or_insert_with(|| file.to_string());
        }
    }

    fn package_json(&mut self, path: &str, json: &serde_json::Value) {
        for section in ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"] {
            for name in json.get(section).and_then(|d| d.as_object()).into_iter().flat_map(|d| d.keys()) {
                self.declare(name, path);
            }
        }
        match json.get("bin") {
            Some(serde_json::Value::String(_)) => {
                let name = json.get("name").and_then(|n| n.as_str()).unwrap_or_default();
                self.own.insert(normalized(name.rsplit('/').next().unwrap_or(name)));
            }
            Some(serde_json::Value::Object(bins)) => self.own.extend(bins.keys().map(|k| normalized(k))),
            _ => {}
        }
    }

    fn pyproject(&mut self, path: &str, toml: &toml::Value) {
        let at = |keys: &[&str]| keys.iter().try_fold(toml, |v, k| v.get(k));
        let requirement =
            |spec: &str| -> String { spec.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect::<String>() };
        let mut names = Vec::new();
        let strings = |v: Option<&toml::Value>| -> Vec<String> {
            v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|i| i.as_str()).map(requirement).collect()
        };
        names.extend(strings(at(&["project", "dependencies"])));
        names.extend(strings(at(&["tool", "uv", "dev-dependencies"])));
        for table in [at(&["project", "optional-dependencies"]), at(&["dependency-groups"])] {
            for group in table.and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values()) {
                names.extend(strings(Some(group)));
            }
        }
        for keys in [&["tool", "poetry", "dependencies"][..], &["tool", "poetry", "dev-dependencies"][..]] {
            names.extend(at(keys).and_then(|t| t.as_table()).into_iter().flat_map(|t| t.keys().cloned()));
        }
        for group in at(&["tool", "poetry", "group"]).and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values()) {
            names.extend(group.get("dependencies").and_then(|t| t.as_table()).into_iter().flat_map(|t| t.keys().cloned()));
        }
        for name in names {
            self.modules.insert(normalized(&name));
            self.declare(&name, path);
        }
        for keys in [&["project", "scripts"][..], &["tool", "poetry", "scripts"][..]] {
            self.own.extend(at(keys).and_then(|t| t.as_table()).into_iter().flat_map(|t| t.keys()).map(|k| normalized(k)));
        }
        if let Some(name) = at(&["project", "name"]).and_then(|n| n.as_str()) {
            self.modules.insert(normalized(name));
        }
    }

    /// Whether a manifest declares this program.
    pub fn declares(&self, program: &str) -> bool {
        self.declared.contains_key(&normalized(program))
    }

    /// Whether the repository builds this executable itself.
    pub fn builds(&self, program: &str) -> bool {
        self.own.contains(&normalized(program))
    }

    /// Whether `python -m <module>` runs code the repository has or declares (its top-level name).
    pub fn has_module(&self, module: &str) -> bool {
        let top = module.split('.').next().unwrap_or(module);
        self.modules.contains(&normalized(top)) || self.declares(top)
    }
}
