//! FORJEN: forge better software, engineering discipline for the age of AI.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use forjen_contract::exit;
use forjen_contract::profile::Mode;

mod backtest;
mod ci;
mod commands;
mod context;
mod engine;
mod evidence;
mod fleet;
mod harness;
mod lab;
mod lifecycle;
mod materialize;
mod mutate;
mod organization;
mod pack;
mod pipeline;
mod remote;
mod render;
mod reports;
mod runs;
mod schedule;
mod trust;
mod verify;

#[derive(Parser)]
#[command(name = "forjen", version, about = "Forge better software, engineering discipline for the age of AI", long_about = None)]
struct Cli {
    /// Work in this directory instead of the current one.
    #[arg(short = 'C', long, global = true, value_name = "DIR")]
    dir: Option<PathBuf>,
    /// Ask another machine instead of this one: its history, its logs, its queue (`forjen runs` and
    /// `forjen engine`). The machines this one can reach are named in the settings of its queue
    /// (`forjen doctor` says which file that is).
    #[arg(long, global = true, value_name = "MACHINE")]
    remote: Option<String>,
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
        /// Read the repository as it was at this commit, from git, instead of the working tree.
        #[arg(long)]
        head: Option<String>,
        /// A coverage report of this code (coverage.py JSON or LCOV): what is complex and untested
        /// is counted as debt too (`crap`).
        #[arg(long, value_name = "FILE")]
        coverage: Option<PathBuf>,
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
        /// The SHA-256 the file given with --profile must have: anything else is refused.
        #[arg(long = "profile-sha256", value_name = "HEX", requires = "profile")]
        profile_sha256: Option<String>,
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
    /// Break the critical functions the profile declares, one small way at a time, and check that their
    /// tests notice.
    Mutate {
        /// Mutate only the declared functions this change edits, compared with this commit.
        #[arg(long)]
        base: Option<String>,
        /// Judge with this profile and no other: for a repository that keeps none of its own.
        #[arg(long, value_name = "FILE")]
        profile: Option<PathBuf>,
        /// The SHA-256 the file given with --profile must have: anything else is refused.
        #[arg(long = "profile-sha256", value_name = "HEX", requires = "profile")]
        profile_sha256: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// What the static gate would have said about each of the last commits, judged against its parent.
    /// Nothing is checked out or run: for calibrating a policy on the project's own history.
    Backtest {
        /// How many commits back.
        #[arg(long, default_value_t = 20, value_name = "N")]
        last: u32,
        /// Judge with this profile where the commits have none.
        #[arg(long, value_name = "FILE")]
        profile: Option<PathBuf>,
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
    /// A guide: start, improve or maintain for a kind of work; architecture, design, testing, security,
    /// observability or regressions for a topic.
    Guide { name: String },
    /// Bring the files FORJEN manages here up to date. Files you edited are kept.
    Update {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
        /// Every working tree of the repository, not only this one.
        #[arg(long)]
        worktrees: bool,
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
    ///
    /// The approval is a person's: an agent cannot give it, and without a terminal the only way is the
    /// fingerprint of exactly the commands shown.
    Trust {
        /// Approve without being asked. Only at a terminal.
        #[arg(long, short)]
        yes: bool,
        #[arg(long)]
        revoke: bool,
        /// Approve exactly the commands with this fingerprint, as `forjen trust` shows it: for a
        /// pipeline, where a person wrote it after reading them.
        #[arg(long, value_name = "ID", conflicts_with = "revoke")]
        fingerprint: Option<String>,
        /// Show and approve the commands of this profile and no other: for a repository that keeps none
        /// of its own.
        #[arg(long, value_name = "FILE", conflicts_with = "revoke")]
        profile: Option<PathBuf>,
        /// The SHA-256 the file given with --profile must have: anything else is refused.
        #[arg(long = "profile-sha256", value_name = "HEX", requires = "profile")]
        profile_sha256: Option<String>,
        /// The state of the approval as JSON. Alone, it approves nothing: exit 0 when approved, 1 when not.
        #[arg(long)]
        json: bool,
    },
    /// Whether a commit's exact tree has a full passing verification on record. Exit 0 if so.
    Certified {
        rev: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Run a command when the machine has room, taking turns with other heavy work. The run is recorded
    /// with its output, and everything it starts is stopped when it ends.
    Run(RunCommand),
    /// The history of runs on this machine: what ran, how it ended, what it used and what it printed.
    Runs {
        #[command(subcommand)]
        command: RunsCommand,
    },
    /// The machine's engine: its queue, its capacity and what an operator can ask of it.
    Engine {
        #[command(subcommand)]
        command: EngineCommand,
    },
    /// What a run creates outside its own processes (a container, a database, a directory), so that it is
    /// counted while it lives and released when the run ends.
    Resource {
        #[command(subcommand)]
        command: ResourceCommand,
    },
    /// What this machine and this repository are missing, and how this FORJEN is installed.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// The FORJEN binary itself: whether a newer release is out, updating it and going back. Not the files
    /// FORJEN manages in a repository (`forjen update`) or a harness (`forjen harness update`).
    #[command(name = "self")]
    SelfBinary {
        #[command(subcommand)]
        command: SelfCommand,
    },
    /// The other tools this harness requires (`[tools.<name>]` in forjen.toml): checked, never installed.
    Tools {
        #[command(subcommand)]
        command: ToolsCommand,
    },
    /// Local packs: reusable knowledge that stays on this machine.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
    /// What the agents of this machine did, what it says about the work and the skills, and proposals to
    /// change the skills: judged, reviewed by a person, published into a pack's source.
    Lab {
        #[command(subcommand)]
        command: lab::LabCommand,
    },
    /// The repositories a team distributes its packs to (`fleet.toml`): where each stands, and bringing
    /// those that lag behind up to date.
    Fleet {
        #[command(subcommand)]
        command: FleetCommand,
    },
    /// An organization's harness: finding its repositories, and what each holds.
    Harness {
        #[command(subcommand)]
        command: HarnessCommand,
    },
    /// What the CI/CD of repositories declares, read without running anything: pipelines, triggers,
    /// jobs and their order, what each step runs, and what could not be resolved.
    Pipeline {
        #[command(subcommand)]
        command: pipeline::PipelineCommand,
    },
    /// The JSON Schema of a document FORJEN reads or writes (profile, lock, verify-report…). Without a
    /// name: the list; with `--json`, the index: each document's version and digest, and which command
    /// prints which.
    Schema {
        name: Option<String>,
        #[arg(long, conflicts_with = "name")]
        json: bool,
        /// What a program may ask of this version beyond reading its documents (`feature-list`).
        #[arg(long, conflicts_with_all = ["name", "json"])]
        features: bool,
    },
    /// Called by the agents' hooks.
    #[command(hide = true)]
    Hook { agent: String, event: String },
    /// The supervisor of one run. Started by `forjen run`; reads its request from standard input.
    #[command(name = "__supervise", hide = true)]
    Supervise {
        /// The name of the queue it serves. Read by the supervisors of other queues, from the process table.
        #[arg(long, default_value = "")]
        queue: String,
        #[arg(long)]
        isolated: bool,
    },
    /// What a supervised command starts as: waits to be released, then becomes the command.
    #[command(name = "__payload", hide = true)]
    Payload {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Subcommand)]
enum SelfCommand {
    /// Whether a newer release is published, and how this binary is installed. One request, cached for an
    /// hour. Exit 0 when the check worked (even with an update available), 2 when offline.
    Check {
        #[arg(long)]
        json: bool,
        /// Ask again instead of using the answer of the last hour.
        #[arg(long)]
        refresh: bool,
    },
    /// Install the latest release (or `--version`). Homebrew and cargo installations are left to their
    /// manager: its command is printed, and run with `--yes`. A standalone installation is downloaded,
    /// checked against its SHA-256 (and its attestation, with `gh`), tried and then linked. Refused (exit 3)
    /// while the engine has work open.
    Update {
        /// The version to install instead of the latest (`0.6.0`).
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
        /// Show what it would do and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// Go back to the version `self update` replaced, when it is still there.
    Rollback {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ToolsCommand {
    /// Each tool the harness requires: on PATH, and its version against the requirement. Exit 0 when all
    /// are met, 1 when one is missing or does not meet it.
    Check {
        /// Also ask each tool whether a newer release is out (`<tool> self check --json`).
        #[arg(long)]
        online: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum HarnessCommand {
    /// Write the files of an organization's harness in DIR: harness.toml, fleet.toml, the organization's
    /// pack source, a README and harness.lock. A file that is already there is kept, never overwritten.
    Init {
        #[arg(value_name = "DIR")]
        target: PathBuf,
        /// The organization: 1 to 40 characters of a-z, 0-9 and `-`. Needed when DIR has no harness.toml.
        #[arg(long)]
        org: Option<String>,
        /// Opt-in files to write as well: github, gitlab, claude, codex, rein.
        #[arg(long, value_delimiter = ',', value_name = "INTEGRATION")]
        with: Vec<String>,
        /// Show the plan and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// The repositories under ROOT, each with its identity, technologies and agent files, and what
    /// clashes. Reads only: nothing found is run and no link is followed. Exit 0 when all were read and
    /// nothing clashes, 1 for an unresolved conflict, 126 when a repository could not be judged.
    Discover {
        root: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Run in the harness root: add each repository under ROOT to fleet.toml (its `id`, its path from the
    /// manifest, its detected tags) and copy the `portable` skills, rules and commands of their legacy
    /// harnesses into the organization's pack source, each with the repositories that held it as its
    /// `consumers`. Adapters, repository-specific files and files holding a credential are never copied,
    /// and the repositories are not written to. A name two repositories hold with different content is a
    /// conflict left out until `forjen harness resolve`. Undo with `forjen rollback` in the harness root.
    Import {
        root: PathBuf,
        /// Show the plan and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// Run in the harness root: record how a conflict (`skill:<n>`, `rule:<n>`, `command:<n>`,
    /// `identity:<id>`) is decided, as a `[[resolution]]` in harness.toml: `take=<repo>` (that repository's
    /// version is the organization's), `skip` (nothing of that name is imported) or `rename=<name>` (the
    /// second version is kept under this name). `forjen harness import` then completes it.
    Resolve {
        /// The conflict, as `import` or `discover` print it.
        id: String,
        /// `take=<repo>`, `skip` or `rename=<name>`.
        choice: String,
        /// Why, in a sentence; recorded with the decision.
        #[arg(long)]
        reason: Option<String>,
        /// Show the decision and change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Run in the harness root: each repository of fleet.toml, where it stands and what `update` would
    /// change there, from the computation `forjen fleet status` uses. A repository that is not at its
    /// fleet path is looked for by its `id` and reported `moved`. Writes nothing. Exit 0 when all are
    /// current, 1 for a change or a move, 126 when one could not be judged.
    Plan(ReportArgs),
    /// Run in the harness root: whether the harness agrees with itself. Exit 1 on an unresolved conflict,
    /// a profile that contradicts `[policy]`, a pack item two packs give, a requires/excludes the tags
    /// contradict, a pack outside the organization's namespace or a credential in a pack; 0 when none;
    /// 126 when harness.toml cannot be read. Writes nothing.
    Validate {
        #[command(flatten)]
        report: ReportArgs,
        /// Judge only the harness root (manifest, packs, fleet ids, conflicts): do not look for the
        /// fleet's repositories. For a CI checkout that holds the harness alone.
        #[arg(long)]
        harness_only: bool,
    },
    /// Run in the harness root: the repositories by state and the conflicts still waiting for a decision.
    /// Writes nothing.
    Status(ReportArgs),
    /// Run in the harness root: refresh its template files, install the organization's packs into its
    /// namespace, run `forjen init` in each fleet entry with `adopt` that has no profile yet, bring the
    /// repositories that lag behind up to date, and rewrite the path of a moved repository in fleet.toml.
    /// A repository that fails is reported and the others go on (exit 1); a rerun converges. A file a person
    /// edited is kept and reported. Nothing is committed, pushed or fetched, and no script runs. Undo the
    /// harness root with `forjen rollback`, a repository with `forjen rollback` there.
    Update {
        /// Also look for a moved repository under this directory (repeatable).
        #[arg(long = "root", value_name = "DIR")]
        roots: Vec<PathBuf>,
        /// Every working tree of each repository, not only the first.
        #[arg(long)]
        worktrees: bool,
        /// Show what it would do and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
}

/// What `harness plan`, `validate` and `status` take.
#[derive(clap::Args)]
struct ReportArgs {
    /// Also look for a moved repository under this directory (repeatable). The directories the fleet's
    /// repositories are in are always searched.
    #[arg(long = "root", value_name = "DIR")]
    roots: Vec<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
struct RunCommand {
    /// Do not wait for room: the command is light. Same as `--profile light`.
    #[arg(long)]
    light: bool,
    /// The resource profile to run under (`forjen engine profiles`). Default: heavy.
    #[arg(long, value_name = "NAME", conflicts_with = "light")]
    profile: Option<String>,
    #[arg(long)]
    label: Option<String>,
    /// Its place in the queue: low, normal, high or urgent.
    #[arg(long, value_enum, default_value = "normal")]
    priority: PriorityArg,
    /// Runs that name the same group never overlap.
    #[arg(long, value_name = "GROUP")]
    exclusive: Option<String>,
    /// What a pass proves: a second run with the same key waits for the first instead of repeating it.
    #[arg(long, value_name = "KEY")]
    key: Option<String>,
    /// Give up if there is no room after this many seconds (exit 75).
    #[arg(long, value_name = "SECONDS")]
    queue_timeout: Option<f64>,
    /// Stop the command after this many seconds (exit 124).
    #[arg(long, value_name = "SECONDS")]
    timeout: Option<f64>,
    /// Stop the command after this many seconds without using the CPU (exit 124).
    #[arg(long, value_name = "SECONDS")]
    stall_timeout: Option<f64>,
    #[arg(long, value_name = "N")]
    min_workers: Option<u32>,
    #[arg(long, value_name = "N")]
    max_workers: Option<u32>,
    /// The command is a test runner: when it fails, tests failed.
    #[arg(long)]
    test: bool,
    /// Try again this many times when the machine fails and not the command.
    #[arg(long, value_name = "N", default_value_t = 0)]
    retries: u32,
    /// Write how the run ended to this file as JSON (`forjen schema run-report`).
    #[arg(long, value_name = "FILE")]
    report: Option<PathBuf>,
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum PriorityArg {
    Low,
    Normal,
    High,
    Urgent,
}

#[derive(Subcommand)]
enum RunsCommand {
    /// The runs that match, newest first.
    List {
        /// Only runs of this repository (its path, or the end of it).
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        state: Option<String>,
        /// Why it did not pass: code, test, infrastructure, oom-confirmed, killed-unknown, timeout…
        #[arg(long)]
        class: Option<String>,
        /// Only runs asked for in the last hours.
        #[arg(long, value_name = "HOURS")]
        since: Option<f64>,
        /// Only runs of this agent session.
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        check: Option<String>,
        /// Only the runs this run started.
        #[arg(long, value_name = "RUN")]
        parent: Option<String>,
        /// Only runs that have not ended.
        #[arg(long)]
        open: bool,
        #[arg(long, default_value_t = 30)]
        limit: u32,
        /// Continue after a page: the `next` of the list before (newest first, so older runs).
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Everything about one run: its events, measurements, resources and incidents.
    Show {
        run: String,
        #[arg(long)]
        json: bool,
    },
    /// Why a run ended as it did, with the evidence, and what is not known.
    Explain {
        run: String,
        #[arg(long)]
        json: bool,
    },
    /// What a run printed. Works while it is still running.
    Logs {
        run: String,
        /// Keep printing until the run ends.
        #[arg(long, short)]
        follow: bool,
        /// Only the last bytes.
        #[arg(long, value_name = "BYTES")]
        tail: Option<usize>,
        /// One JSON record per line, with the stream and the time of each.
        #[arg(long)]
        json: bool,
        /// Only the records after this one (the `seq` of a JSON record): resume where a reader stopped.
        #[arg(long, value_name = "SEQ", conflicts_with = "tail")]
        after: Option<u64>,
    },
    /// Write the finished runs as JSON lines, to merge into another machine's history.
    Export {
        #[arg(long, value_name = "HOURS")]
        since: Option<f64>,
        #[arg(long, short, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Merge another machine's export into this history. Importing twice adds nothing.
    Import {
        /// The export, or `-` for standard input.
        file: String,
    },
    /// Record a run another system made (a CI job, a deploy): `forjen schema external-run`.
    Observe {
        /// The report, or `-` for standard input.
        file: String,
    },
    /// Stop a run, or take it out of the queue.
    Cancel { run: String },
    /// Apply the retention of this machine now.
    Prune,
    /// Bring the finished runs of other machines into this history. Their logs stay where they were
    /// written and are read from there (`runs logs RUN --remote MACHINE`). Without a name: every
    /// machine this queue knows.
    Sync {
        machines: Vec<String>,
        /// How far back to ask. By default, since the last time.
        #[arg(long, value_name = "HOURS")]
        since: Option<f64>,
    },
    /// The run this process is part of: its identifier, and exit 0. Exit 1 when it is part of none.
    /// Proven by the process's ancestry, not by the environment.
    Current,
}

#[derive(Subcommand)]
enum ScheduleCommand {
    /// Write the unit and start it. As root on Linux it is a unit of the system, and needs --user.
    Install {
        /// Seconds between two passes.
        #[arg(long, default_value_t = 300)]
        every: u64,
        /// The binary to call, when it should not be the one running now (a path that outlives upgrades).
        #[arg(long)]
        binary: Option<PathBuf>,
        /// As root: the user maintenance runs as, one that may write this machine's queue.
        #[arg(long)]
        user: Option<String>,
    },
    /// Whether the unit is there and when maintenance last ran.
    Status {
        /// As root: the user whose maintenance is asked about.
        #[arg(long)]
        user: Option<String>,
    },
    Remove {
        /// As root: the user whose maintenance is removed.
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
enum EngineCommand {
    /// The queue, the capacity and the open runs, for a person.
    Status,
    /// The same as one JSON document (`forjen schema engine-snapshot`). Changes nothing.
    Snapshot {
        /// How many finished runs to include.
        #[arg(long, default_value_t = 20)]
        history: u32,
    },
    /// What this engine holds, for another engine on the same machine to count.
    Reservations,
    /// The resource profiles of this machine.
    Profiles,
    /// Close the runs whose supervisors died and release what they provably left behind.
    Reconcile {
        #[arg(long)]
        json: bool,
        /// Take over a queue that another machine left with runs open: they are closed as abandoned.
        /// Only when that machine no longer uses this directory.
        #[arg(long)]
        adopt: bool,
    },
    /// Hold new admissions for a while. Runs already going continue.
    Pause {
        #[arg(long, default_value_t = 15)]
        minutes: u32,
    },
    /// End a pause.
    Resume,
    /// Everything that keeps the queue true while nothing runs: close what died, release what it
    /// provably left, apply retention, compact the ledger. For the machine's scheduler to call.
    Maintain {
        #[arg(long)]
        json: bool,
        /// Print nothing when there was nothing to do.
        #[arg(long)]
        quiet: bool,
        /// Record that this is called every so many seconds: `doctor` then says when it stops arriving.
        #[arg(long)]
        every: Option<u64>,
    },
    /// Have the machine's scheduler (launchd, a systemd timer) call `engine maintain`.
    Schedule {
        #[command(subcommand)]
        command: ScheduleCommand,
    },
    /// Ask for one operation with an identifier of the caller: asking twice does it once.
    Operate {
        /// cancel, withdraw, suspend, continue, priority, pause or resume.
        action: String,
        /// The run it is about, when it is about one.
        #[arg(long, default_value = "")]
        run: String,
        /// 32 hexadecimal characters chosen by the caller.
        #[arg(long)]
        id: Option<String>,
        /// The parameters of the action as JSON: `{"level": 2}`, `{"minutes": 10}`.
        #[arg(long, default_value = "null")]
        params: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ResourceCommand {
    /// Put a resource on the books of a run. Prints the token to store on the resource itself.
    Register {
        /// What it is: `container`, `postgres-database`, or any kind this machine has an adapter for.
        #[arg(long)]
        kind: String,
        #[arg(long)]
        name: String,
        /// The run it belongs to. Default: the run this command is inside.
        #[arg(long)]
        run: Option<String>,
        /// Memory its processes will hold, counted against the machine's memory while it lives.
        #[arg(long, default_value_t = 0)]
        memory_mb: u64,
        /// Storage it will take on disk, counted against the free disk.
        #[arg(long, default_value_t = 0)]
        disk_mb: u64,
        /// Storage it will take in tmpfs. tmpfs lives in memory: it is counted against memory too.
        #[arg(long, default_value_t = 0)]
        tmpfs_mb: u64,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Create a private directory that is removed when the run ends. Prints its path.
    Tempdir {
        #[arg(long)]
        run: Option<String>,
    },
    /// Say that you removed a resource yourself. Believed only if it is really gone.
    Release {
        #[arg(long)]
        kind: String,
        #[arg(long)]
        name: String,
    },
    /// The resources that are registered and not released.
    List {
        /// Also the released ones.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum FleetCommand {
    /// Where each repository of the fleet stands. Exit 0 when all are current, 1 when one drifts, 126 when
    /// one cannot be read.
    Status {
        #[arg(long, default_value = "fleet.toml", value_name = "FILE")]
        manifest: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Update the repositories that only lag behind; one whose profile disagrees with the fleet is left to
    /// a person.
    Apply {
        #[arg(long, default_value = "fleet.toml", value_name = "FILE")]
        manifest: PathBuf,
        /// Every working tree of each repository.
        #[arg(long)]
        worktrees: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PackCommand {
    /// The packs available on this machine.
    List {
        #[arg(long)]
        json: bool,
    },
    /// What a pack holds.
    Show { name: String },
    /// Save this repository's declared commands as a local pack.
    Save { name: String },
    /// Add a pack from a directory, after checking that it is only data. A pack that changes takes a new
    /// version; the one it replaces is kept.
    Add {
        /// The pack's directory. Its id differs from the global `--dir`, which would otherwise take this value
        /// and place the command (its organization, its repository) at the pack instead of where it is run.
        #[arg(id = "pack_dir", value_name = "DIR")]
        dir: PathBuf,
    },
    /// Judge a pack (by name, or a directory) as one repository would receive it: the form of its skills,
    /// the files they point to, what looks like a secret, the budgets of a session, near duplicates.
    Lint {
        target: String,
        /// The repository to judge the selection for (default: this one).
        #[arg(long)]
        repo: Option<String>,
        /// Its tags (default: this repository's profile).
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Fail on warnings too.
        #[arg(long)]
        strict: bool,
        #[arg(long)]
        json: bool,
    },
    /// The versions of a pack this machine has held.
    History {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Bring back the version of a pack kept before this one (or `--to VERSION`). Repositories follow with
    /// `forjen update`.
    Rollback {
        name: String,
        #[arg(long, value_name = "VERSION")]
        to: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();
    match &cli.command {
        Command::Supervise { .. } => {
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let asked = stop.clone();
            let _ = ctrlc::set_handler(move || asked.store(true, std::sync::atomic::Ordering::Relaxed));
            std::process::exit(forjen_engine::client::supervisor_main(stop));
        }
        Command::Payload { args } => std::process::exit(forjen_engine::client::payload_main(args)),
        Command::Hook { agent, event } => std::process::exit(commands::hook(agent, event)),
        _ => {}
    }
    // With a run in flight an interrupt cancels it and lets the command finish its report; one with
    // nothing running ends at once, and so does a second one, unless it is the first heard twice.
    let _ = ctrlc::set_handler(|| {
        if engine::interrupted() {
            std::process::exit(130);
        }
    });
    let dir = cli.dir.clone().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("."));
    let asked = match cli.remote.clone() {
        Some(machine) => ask_remote(&cli.command, &machine),
        None => dispatch(cli, &dir),
    };
    let code = match asked {
        Ok(code) => code,
        Err(why) => {
            eprintln!("forjen: {why}");
            exit::UNABLE
        }
    };
    std::process::exit(if engine::stopping() { 130 } else { code });
}

/// Sends the command to another machine's FORJEN. Only what reads its history and its queue, or asks
/// its queue for something: everything else is about the machine and the code it is typed on.
fn ask_remote(command: &Command, machine: &str) -> Result<i32, String> {
    use EngineCommand as Queue;
    use RunsCommand as Runs;
    let travels = match command {
        Command::Runs { command } => {
            matches!(
                command,
                Runs::List { .. } | Runs::Show { .. } | Runs::Logs { .. } | Runs::Explain { .. } | Runs::Export { .. } | Runs::Cancel { .. }
            )
        }
        Command::Engine { command } => {
            matches!(command, Queue::Status | Queue::Snapshot { .. } | Queue::Profiles | Queue::Operate { .. } | Queue::Pause { .. } | Queue::Resume)
        }
        _ => false,
    };
    if !travels {
        return Err("--remote reads another machine's history and logs and speaks to its queue (runs list, show, logs, explain, export, cancel; \
                    engine status, snapshot, profiles, operate, pause, resume): this command only works where it is typed"
            .into());
    }
    let typed: Vec<String> = std::env::args().skip(1).collect();
    remote::forward(machine, &remote::without_remote(&typed))
}

fn dispatch(cli: Cli, dir: &std::path::Path) -> Result<i32, String> {
    // The binary's own life cycle reads no repository and works for no organization.
    if let Command::SelfBinary { command } = cli.command {
        return self_command(command);
    }
    let ctx = context::Ctx::locate(dir)?;
    context::activate(&ctx)?;
    match cli.command {
        Command::Check { fresh, head, coverage, json } => {
            commands::check(&ctx, json, fresh, &commands::Reading { head: head.as_deref(), coverage: coverage.as_deref() })
        }
        command @ (Command::Init { .. } | Command::Update { .. } | Command::Rollback | Command::Uninstall { .. }) => harness_command(&ctx, command),
        Command::Verify { base, only, static_only, fresh, head, profile, profile_sha256, coverage, base_coverage, only_coverage, json } => {
            let coverage = reports::Flags { head: coverage, base: base_coverage, only: only_coverage };
            let profile = context::Given { path: profile, sha256: profile_sha256 };
            commands::verify(&ctx, commands::VerifyArgs { base, only, static_only, fresh, head, profile, coverage, json })
        }
        Command::Mutate { base, profile, profile_sha256, json } => {
            mutate::run(&ctx, mutate::Args { base, given: context::Given { path: profile, sha256: profile_sha256 }, json })
        }
        command @ (Command::Measure { .. } | Command::Explain { .. } | Command::Guide { .. } | Command::Schema { .. } | Command::Backtest { .. }) => {
            reading_command(&ctx, command)
        }
        Command::Trust { yes, revoke, fingerprint, profile, profile_sha256, json } => {
            let given = context::Given { path: profile, sha256: profile_sha256 };
            commands::trust_cmd(&ctx, commands::TrustArgs { yes, revoke, fingerprint, given, json })
        }
        Command::Certified { rev, json } => commands::certified(&ctx, rev.as_deref(), json),
        Command::Doctor { json } => commands::doctor(&ctx, json),
        Command::Tools { command: ToolsCommand::Check { online, json } } => lifecycle::tools::check(&ctx, online, json),
        Command::Pack { command } => pack_command(&ctx, command),
        Command::Lab { command } => lab::command(command),
        Command::Harness { command } => organization_command(dir, command),
        Command::Pipeline { command } => pipeline::command(dir, command),
        Command::Fleet { command } => fleet_command(&ctx, command),
        machine => machine_command(&ctx, machine),
    }
}

fn self_command(command: SelfCommand) -> Result<i32, String> {
    use lifecycle::selfcmd;
    match command {
        SelfCommand::Check { json, refresh } => selfcmd::check(json, refresh),
        SelfCommand::Update { version, dry_run, yes } => selfcmd::update(&selfcmd::UpdateArgs { version, dry_run, yes }),
        SelfCommand::Rollback { dry_run, yes } => selfcmd::rollback(dry_run, yes),
    }
}

fn fleet_command(ctx: &context::Ctx, command: FleetCommand) -> Result<i32, String> {
    match command {
        FleetCommand::Status { manifest, json } => fleet::status(&ctx.root.join(manifest), json),
        FleetCommand::Apply { manifest, worktrees, dry_run, yes } => fleet::apply(&ctx.root.join(manifest), worktrees, dry_run, yes),
    }
}

/// An organization's harness: what is found in a workspace, and what the organization decided.
fn organization_command(dir: &std::path::Path, command: HarnessCommand) -> Result<i32, String> {
    match command {
        HarnessCommand::Init { target, org, with, dry_run, yes } => {
            organization::scaffold::init(&organization::scaffold::Args { dir: &dir.join(target), org: org.as_deref(), with: &with, dry_run, yes })
        }
        HarnessCommand::Discover { root, json } => organization::discover(&dir.join(&root), &root.display().to_string(), json),
        HarnessCommand::Import { root, dry_run, yes } => {
            organization::import::run(&organization::import::Args { dir, root: &dir.join(&root), shown: &root.display().to_string(), dry_run, yes })
        }
        HarnessCommand::Resolve { id, choice, reason, dry_run } => {
            organization::resolve::run(&organization::resolve::Args { dir, id: &id, choice: &choice, reason: reason.as_deref(), dry_run })
        }
        HarnessCommand::Plan(given) => organization::report::plan(&report_args(dir, &given)),
        HarnessCommand::Validate { report, harness_only } => organization::report::validate(&report_args(dir, &report), harness_only),
        HarnessCommand::Status(given) => organization::report::status(&report_args(dir, &given)),
        HarnessCommand::Update { roots, worktrees, dry_run, yes } => {
            organization::update::run(&organization::update::Args { dir, roots: &roots, worktrees, dry_run, yes })
        }
    }
}

fn report_args<'a>(dir: &'a std::path::Path, given: &'a ReportArgs) -> organization::report::Args<'a> {
    organization::report::Args { dir, roots: &given.roots, json: given.json }
}

/// The commands that only read and tell: they change nothing and judge no change.
fn reading_command(ctx: &context::Ctx, command: Command) -> Result<i32, String> {
    match command {
        Command::Measure { files, json } => commands::measure(ctx, &files, json),
        Command::Explain { rule } => commands::explain(ctx, rule.as_deref()),
        Command::Guide { name } => commands::guide(ctx, &name),
        Command::Backtest { last, profile, json } => backtest::run(ctx, backtest::Args { last, profile, json }),
        Command::Schema { name, json, features } => commands::schema(name.as_deref(), json, features),
        _ => Ok(exit::PASS),
    }
}

/// The commands about the machine and what runs on it, whatever the project.
fn machine_command(ctx: &context::Ctx, command: Command) -> Result<i32, String> {
    match command {
        Command::Run(run) => runs::run(ctx, run_args(run)),
        Command::Runs { command } => runs_command(ctx, command),
        Command::Engine { command } => engine_command(ctx, command),
        Command::Resource { command } => resource_command(command),
        // The hooks and the two internal commands were answered before a project was looked for.
        _ => Ok(exit::PASS),
    }
}

fn run_args(run: RunCommand) -> runs::RunArgs {
    let priority = match run.priority {
        PriorityArg::Low => -1,
        PriorityArg::Normal => 0,
        PriorityArg::High => 1,
        PriorityArg::Urgent => 2,
    };
    runs::RunArgs {
        command: run.command,
        light: run.light,
        profile: run.profile,
        label: run.label,
        priority,
        exclusive: run.exclusive,
        key: run.key,
        queue_timeout: run.queue_timeout,
        timeout: run.timeout,
        stall_timeout: run.stall_timeout,
        min_workers: run.min_workers,
        max_workers: run.max_workers,
        test: run.test,
        retries: run.retries,
        report: run.report,
    }
}

fn runs_command(ctx: &context::Ctx, command: RunsCommand) -> Result<i32, String> {
    match command {
        RunsCommand::List { repo, state, class, since, session, check, parent, open, limit, cursor, json } => {
            runs::list(runs::ListArgs { repo, state, class, since_hours: since, session, check, parent, open, limit, cursor, json })
        }
        RunsCommand::Show { run, json } => runs::show(&run, json),
        RunsCommand::Explain { run, json } => runs::explain(&run, json),
        RunsCommand::Logs { run, follow, tail, json, after } => runs::logs(&run, follow, tail, json, after),
        RunsCommand::Export { since, out } => runs::export(since, out.as_deref()),
        RunsCommand::Import { file } => runs::import(&file),
        RunsCommand::Observe { file } => runs::observe(&file),
        RunsCommand::Current => runs::current(),
        RunsCommand::Cancel { run } => runs::operate(ctx, None, "cancel", &run, serde_json::Value::Null, false),
        RunsCommand::Prune => runs::prune(),
        RunsCommand::Sync { machines, since } => remote::sync(&machines, since),
    }
}

fn engine_command(ctx: &context::Ctx, command: EngineCommand) -> Result<i32, String> {
    match command {
        EngineCommand::Status => runs::status(),
        EngineCommand::Snapshot { history } => runs::snapshot(history),
        EngineCommand::Reservations => runs::reservations(),
        EngineCommand::Profiles => runs::profiles(),
        EngineCommand::Reconcile { json, adopt } => runs::reconcile(json, adopt),
        EngineCommand::Pause { minutes } => runs::operate(ctx, None, "pause", "", serde_json::json!({ "minutes": minutes }), false),
        EngineCommand::Resume => runs::operate(ctx, None, "resume", "", serde_json::Value::Null, false),
        EngineCommand::Maintain { json, quiet, every } => runs::maintain(json, quiet, every),
        EngineCommand::Schedule { command } => match command {
            ScheduleCommand::Install { every, binary, user } => schedule::install(&schedule::Install { every, binary, user }),
            ScheduleCommand::Status { user } => schedule::status(user.as_deref()),
            ScheduleCommand::Remove { user } => schedule::remove(user.as_deref()),
        },
        EngineCommand::Operate { action, run, id, params, json } => {
            let params = serde_json::from_str(&params).map_err(|e| format!("--params is not JSON: {e}"))?;
            runs::operate(ctx, id, &action, &run, params, json)
        }
    }
}

fn resource_command(command: ResourceCommand) -> Result<i32, String> {
    match command {
        ResourceCommand::Register { kind, name, run, memory_mb, disk_mb, tmpfs_mb, note } => {
            runs::resource_register(runs::ResourceArgs { kind, name, run, memory_mb, disk_mb, tmpfs_mb, note })
        }
        ResourceCommand::Tempdir { run } => runs::resource_tempdir(run),
        ResourceCommand::Release { kind, name } => runs::resource_release(&kind, &name),
        ResourceCommand::List { all, json } => runs::resource_list(all, json),
    }
}

/// The life cycle of what FORJEN writes in a repository.
fn harness_command(ctx: &context::Ctx, command: Command) -> Result<i32, String> {
    let only_looks =
        matches!(command, Command::Init { dry_run: true, .. } | Command::Update { dry_run: true, .. } | Command::Uninstall { dry_run: true, .. });
    let _turn = if only_looks { None } else { Some(harness::turn(ctx)?) };
    let result = match command {
        Command::Init { mode, agents, packs, dry_run, yes } => {
            let mode = mode.map(|m| match m {
                ModeArg::Versioned => Mode::Versioned,
                ModeArg::Local => Mode::Local,
            });
            let report = commands::diagnose(ctx, &packs, false)?;
            harness::Apply { ctx, dry_run, yes }.init(&report, mode, agents, harness::Enrol { packs, ..Default::default() })
        }
        Command::Update { dry_run, yes, worktrees: true } => harness::update_worktrees(ctx, dry_run, yes),
        Command::Update { dry_run, yes, .. } => harness::Apply { ctx, dry_run, yes }.update(),
        Command::Uninstall { purge, dry_run, yes } => harness::Apply { ctx, dry_run, yes }.uninstall(purge),
        _ => harness::rollback(ctx),
    };
    result.map(|()| exit::PASS)
}

fn pack_command(ctx: &context::Ctx, command: PackCommand) -> Result<i32, String> {
    match command {
        PackCommand::List { json } => pack::list(json),
        PackCommand::Show { name } => pack::show(&name),
        PackCommand::Save { name } => pack::save(ctx, &name),
        PackCommand::Add { dir } => pack::add(&dir),
        PackCommand::Lint { target, repo, tags, strict, json } => {
            let profile_tags = || ctx.profile().ok().flatten().map(|p| p.harness.tags).unwrap_or_default();
            // The identity is this repository's own, so it only goes with its own name.
            let own = repo.is_none().then(|| organization::identity::of(&ctx.root));
            let id = match own {
                Some(organization::identity::Identity::Known(id)) => id,
                _ => String::new(),
            };
            let args =
                pack::lint::Args { target, repo: repo.unwrap_or_else(|| ctx.repo_name()), id, tags: tags.unwrap_or_else(profile_tags), strict, json };
            pack::lint::lint(&args)
        }
        PackCommand::History { name, json } => pack::history::list(&name, json),
        PackCommand::Rollback { name, to } => pack::history::rollback(&name, to.as_deref()),
    }
}

#[cfg(test)]
mod contract_tests;
