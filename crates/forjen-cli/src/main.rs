//! FORJEN: forge better software, engineering discipline for the age of AI.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use forjen_contract::exit;
use forjen_contract::profile::Mode;

mod commands;
mod context;
mod evidence;
mod exec;
mod harness;
mod materialize;
mod render;
mod reports;
mod trust;
mod verify;

#[derive(Parser)]
#[command(name = "forjen", version, about = "Forge better software, engineering discipline for the age of AI", long_about = None)]
struct Cli {
    /// Work in this directory instead of the current one.
    #[arg(short = 'C', long, global = true, value_name = "DIR")]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    /// The profile and the agent files are committed with the repository.
    Versioned,
    /// Nothing is committed: the profile lives beside the git data and the files are excluded locally.
    Local,
}

#[derive(Subcommand)]
enum Command {
    /// Describe a repository without running anything of it: stacks, commands, debt, hotspots.
    Check {
        /// Analyze every file again instead of reusing the analysis cache.
        #[arg(long)]
        fresh: bool,
        #[arg(long)]
        json: bool,
    },
    /// Install FORJEN here: a profile with the commands found, and the files each agent reads.
    Init {
        #[arg(long, value_enum)]
        mode: Option<ModeArg>,
        /// Agents to install for (claude, codex). Default: both.
        #[arg(long, value_delimiter = ',')]
        agents: Option<Vec<String>>,
        /// Also use this local pack to recognize the project (repeatable).
        #[arg(long = "pack", value_name = "NAME")]
        packs: Vec<String>,
        /// Show the plan and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// Judge the current change: what it made worse, and whether the project's own checks pass.
    Verify {
        /// Compare with this commit instead of where the branch left the integration branch.
        #[arg(long)]
        base: Option<String>,
        /// Run only this check (repeatable). The result is partial and certifies nothing.
        #[arg(long = "only", value_name = "CHECK")]
        only: Vec<String>,
        /// Judge quality and policy only; run none of the project's commands.
        #[arg(long = "static")]
        static_only: bool,
        /// Run every check again instead of reusing earlier passes, and analyze every file again instead
        /// of reusing the analysis cache.
        #[arg(long)]
        fresh: bool,
        /// Judge this commit instead of what is checked out (with --static).
        #[arg(long, value_name = "REV")]
        head: Option<String>,
        /// Use this profile where the repository has none.
        #[arg(long, value_name = "FILE")]
        profile: Option<PathBuf>,
        /// Judge CRAP and the coverage of the changed lines with this report (coverage.py JSON or LCOV).
        #[arg(long, value_name = "FILE")]
        coverage: Option<PathBuf>,
        /// The report the base's own run produced: coverage that fell is judged too.
        #[arg(long = "base-coverage", value_name = "FILE")]
        base_coverage: Option<PathBuf>,
        /// Judge only the coverage rules; run nothing of the project.
        #[arg(long = "only-coverage")]
        only_coverage: bool,
        #[arg(long)]
        json: bool,
    },
    /// What FORJEN measures in these files: every function and class with its numbers.
    Measure {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// What a rule protects and how to fix a finding of it. Without a rule: the list.
    Explain { rule: Option<String> },
    /// The guide for a kind of work: start, improve or maintain.
    Guide { name: String },
    /// Bring the files FORJEN manages here up to date. Files you edited are kept.
    Update {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
    /// Undo the last change FORJEN made to this working tree.
    Rollback,
    /// Remove what FORJEN installed here, and only that.
    Uninstall {
        /// Also remove the local profile and the evidence kept for this repository.
        #[arg(long)]
        purge: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
    /// Read and approve the commands this repository asks FORJEN to run on this machine.
    Trust {
        #[arg(long, short)]
        yes: bool,
        #[arg(long)]
        revoke: bool,
    },
    /// Whether a commit's exact tree has a full passing verification on record. Exit 0 if so.
    Certified {
        rev: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Run a command when the machine has room, taking turns with other heavy work.
    Run {
        /// Do not wait for a slot: the command is light.
        #[arg(long)]
        light: bool,
        #[arg(long)]
        label: Option<String>,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// What this machine and this repository are missing.
    Doctor,
    /// Local packs: reusable knowledge that stays on this machine.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
    /// The JSON Schema of a document FORJEN reads or writes (profile, lock, verify-report…). Without a
    /// name: the list.
    Schema { name: Option<String> },
    /// Called by the agents' hooks.
    #[command(hide = true)]
    Hook { agent: String, event: String },
}

#[derive(Subcommand)]
enum PackCommand {
    /// The packs available on this machine.
    List,
    /// What a pack holds.
    Show { name: String },
    /// Save this repository's declared commands as a local pack.
    Save { name: String },
    /// Add a pack from a directory, after checking that it is only data.
    Add { dir: PathBuf },
}

fn main() {
    let cli = Cli::parse();
    let _ = ctrlc::set_handler(|| {
        exec::stop_all();
        std::process::exit(130);
    });
    if let Command::Hook { agent, event } = &cli.command {
        std::process::exit(commands::hook(agent, event));
    }
    let dir = cli.dir.clone().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("."));
    let code = match dispatch(cli, &dir) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("forjen: {why}");
            exit::UNABLE
        }
    };
    std::process::exit(code);
}

fn dispatch(cli: Cli, dir: &std::path::Path) -> Result<i32, String> {
    let ctx = context::Ctx::locate(dir)?;
    match cli.command {
        Command::Check { fresh, json } => commands::check(&ctx, json, fresh),
        command @ (Command::Init { .. } | Command::Update { .. } | Command::Rollback | Command::Uninstall { .. }) => harness_command(&ctx, command),
        Command::Verify { base, only, static_only, fresh, head, profile, coverage, base_coverage, only_coverage, json } => {
            let coverage = reports::Flags { head: coverage, base: base_coverage, only: only_coverage };
            commands::verify(&ctx, commands::VerifyArgs { base, only, static_only, fresh, head, profile, coverage, json })
        }
        Command::Measure { files, json } => commands::measure(&ctx, &files, json),
        Command::Explain { rule } => commands::explain(&ctx, rule.as_deref()),
        Command::Guide { name } => commands::guide(&ctx, &name),
        Command::Trust { yes, revoke } => commands::trust_cmd(&ctx, yes, revoke),
        Command::Certified { rev, json } => commands::certified(&ctx, rev.as_deref(), json),
        Command::Run { light, label, command } => commands::run(&ctx, &command, light, label),
        Command::Doctor => commands::doctor(&ctx),
        Command::Schema { name } => commands::schema(name.as_deref()),
        Command::Pack { command } => pack_command(&ctx, command),
        Command::Hook { .. } => Ok(exit::PASS),
    }
}

/// The life cycle of what FORJEN writes in a repository.
fn harness_command(ctx: &context::Ctx, command: Command) -> Result<i32, String> {
    let result = match command {
        Command::Init { mode, agents, packs, dry_run, yes } => {
            let mode = mode.map(|m| match m {
                ModeArg::Versioned => Mode::Versioned,
                ModeArg::Local => Mode::Local,
            });
            let report = commands::diagnose(ctx, &packs, false)?;
            harness::Apply { ctx, dry_run, yes }.init(&report, mode, agents, packs)
        }
        Command::Update { dry_run, yes } => harness::Apply { ctx, dry_run, yes }.update(),
        Command::Uninstall { purge, dry_run, yes } => harness::Apply { ctx, dry_run, yes }.uninstall(purge),
        _ => harness::rollback(ctx),
    };
    result.map(|()| exit::PASS)
}

fn pack_command(ctx: &context::Ctx, command: PackCommand) -> Result<i32, String> {
    match command {
        PackCommand::List => commands::pack_list(),
        PackCommand::Show { name } => commands::pack_show(&name),
        PackCommand::Save { name } => commands::pack_save(ctx, &name),
        PackCommand::Add { dir } => commands::pack_add(&dir),
    }
}
