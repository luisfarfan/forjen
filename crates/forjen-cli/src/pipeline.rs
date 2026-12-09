//! `forjen pipeline discover`: what the CI/CD of one or more repositories declares, read as text. Nothing
//! is run, fetched or written; a reference that cannot be resolved from what is on disk is said, with its
//! reason.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use forjen_contract::exit;
use forjen_contract::pipeline::{PipelineMap, RepoPipelines};

use crate::context::VERSION;
use crate::organization::identity::{self, Identity};

#[derive(Subcommand)]
pub enum PipelineCommand {
    /// Read the pipelines of repositories (default: this directory). Repositories read together resolve
    /// each other's actions and workflows.
    Discover {
        #[arg(value_name = "DIR")]
        dirs: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

pub fn command(dir: &Path, command: PipelineCommand) -> Result<i32, String> {
    match command {
        PipelineCommand::Discover { dirs, json } => {
            let map = discover(dir, &dirs)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&map).map_err(|e| e.to_string())?);
            } else {
                print(&map);
            }
            Ok(exit::PASS)
        }
    }
}

/// The map of the repositories named (each relative to `dir`), or of `dir` itself.
pub fn discover(dir: &Path, dirs: &[PathBuf]) -> Result<PipelineMap, String> {
    let roots: Vec<PathBuf> = if dirs.is_empty() { vec![dir.to_path_buf()] } else { dirs.iter().map(|d| dir.join(d)).collect() };
    for root in &roots {
        if !root.is_dir() {
            return Err(format!("{}: not a directory", root.display()));
        }
    }
    let refs: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    let mut repos = forjen_static::pipeline::discover(&refs);
    for (repo, root) in repos.iter_mut().zip(&roots) {
        if let Identity::Known(id) = identity::of(root) {
            repo.id = id;
        }
        if repo.repo.is_empty() {
            repo.repo = root.canonicalize().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        }
    }
    Ok(PipelineMap { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), repos })
}

fn print(map: &PipelineMap) {
    for repo in &map.repos {
        print_repo(repo);
    }
}

fn print_repo(repo: &RepoPipelines) {
    let s = &repo.summary;
    let systems = if repo.systems.is_empty() { "no CI found".to_string() } else { repo.systems.join(", ") };
    println!(
        "{} ({systems}): {} pipeline(s), {} job(s), {} verify, {} deploy; {} reference(s) resolved, {} unknown",
        repo.repo, s.pipelines, s.jobs, s.verifying_jobs, s.deploying_jobs, s.resolved, s.unknown
    );
    for p in &repo.pipelines {
        let triggers: Vec<&str> = p.triggers.iter().map(|t| t.event.as_str()).collect();
        let role = if p.reusable { ", called by others" } else { "" };
        println!(
            "  {} [{}]{role}: on {}; {} job(s), chain of {}",
            p.file,
            if p.name.is_empty() { "-" } else { &p.name },
            triggers.join(", "),
            p.jobs.len(),
            p.depth
        );
        for j in &p.jobs {
            let kinds: Vec<&str> = j.kinds.iter().map(|k| k.name()).collect();
            let needs = if j.needs.is_empty() { String::new() } else { format!(" after {}", j.needs.join(", ")) };
            let matrix = j.matrix_size.map(|n| format!(" ×{n}")).unwrap_or_default();
            let deploy = if j.deploys {
                format!(" → deploys{}", if j.environment.is_empty() { String::new() } else { format!(" to {}", j.environment) })
            } else {
                String::new()
            };
            println!("    {}{matrix}{needs}: {}{deploy}", j.id, if kinds.is_empty() { "-".to_string() } else { kinds.join(", ") });
        }
    }
    for u in repo.unknowns.iter().take(20) {
        println!("  unknown: {} ({}): {}", u.what, if u.file.is_empty() { "-" } else { &u.file }, u.reason);
    }
    if repo.unknowns.len() > 20 {
        println!("  … and {} more unknown (see --json)", repo.unknowns.len() - 20);
    }
}
