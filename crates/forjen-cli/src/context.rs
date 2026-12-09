//! Where a command runs: the repository, its profile, and the places FORJEN keeps its own state.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use forjen_contract::profile::Profile;
use forjen_contract::report::ProfileUsed;
use forjen_static::policy_delta::PROFILE_FILE;
use forjen_static::vcs::Repo;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LOCK_FILE: &str = "forjen.lock";

pub struct Ctx {
    pub repo: Option<Repo>,
    /// The repository root, or the directory the command was started in when there is no repository.
    pub root: PathBuf,
    /// The directory the command was started in (canonical): `root` or a directory under it.
    pub cwd: PathBuf,
}

/// A profile named on the command line, and the bytes it must have when whoever names it knows them.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub path: Option<PathBuf>,
    pub sha256: Option<String>,
}

/// The profile a command judges with, and which one it was: read once, so what is reported is what
/// was used.
pub struct Chosen {
    pub profile: Profile,
    pub used: ProfileUsed,
}

fn sha256_of(text: &str) -> String {
    forjen_static::packs::sha256_hex(text.as_bytes())
}

/// Reads the profile a caller named. With `sha256`, the file must be exactly those bytes: one that was
/// rewritten after its caller wrote it is refused, not obeyed.
pub fn read_given(path: &Path, sha256: Option<&str>) -> Result<Chosen, String> {
    // Read through a limit: a file that grows while it is read is refused, not swallowed.
    let limit = forjen_static::safe::MAX_FILE_BYTES;
    let mut text = String::new();
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let read = file.take(limit + 1).read_to_string(&mut text).map_err(|e| format!("{}: {e}", path.display()))?;
    if read as u64 > limit {
        return Err(format!("{} is larger than {limit} bytes: too large to be a profile", path.display()));
    }
    let found = sha256_of(&text);
    if let Some(wanted) = sha256.filter(|wanted| !wanted.eq_ignore_ascii_case(&found)) {
        return Err(format!(
            "{} is not the profile that was asked for: its SHA-256 is {found}, not {wanted}. Nothing was judged with it",
            path.display()
        ));
    }
    let profile = Profile::from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Chosen { profile, used: ProfileUsed { source: "given".into(), sha256: found } })
}

impl Ctx {
    pub fn locate(dir: &Path) -> Result<Ctx, String> {
        let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
        match Repo::discover(&dir) {
            Ok(Some(repo)) => {
                let root = repo.root().canonicalize().unwrap_or_else(|_| repo.root().to_path_buf());
                Ok(Ctx { repo: Some(repo), root, cwd: dir })
            }
            Ok(None) | Err(_) => Ok(Ctx { repo: None, root: dir.clone(), cwd: dir }),
        }
    }

    /// The profile on disk: the repository's own, or the local one this machine keeps for it.
    pub fn profile(&self) -> Result<Option<Profile>, String> {
        match forjen_static::safe::read_text(&self.root, PROFILE_FILE, forjen_static::safe::MAX_FILE_BYTES) {
            Some(text) => Profile::from_toml(&text).map(Some).map_err(|e| format!("{PROFILE_FILE}: {e}")),
            None => self.local_profile(),
        }
    }

    /// The profile a command that runs the project's commands judges with. One named on the command
    /// line is the only one read: the repository must keep none of its own, since that one would be
    /// the profile of any other command here, and a local profile is not looked at. Without a name:
    /// the repository's own, else the local one.
    pub fn chosen(&self, given: &Given) -> Result<Option<Chosen>, String> {
        let Some(path) = &given.path else {
            return self.own_or_local();
        };
        if self.root.join(PROFILE_FILE).symlink_metadata().is_ok() {
            return Err(format!(
                "this repository has its own {PROFILE_FILE}, which is the profile of every command here: --profile is for a repository that keeps none. Nothing was read from {}",
                path.display()
            ));
        }
        read_given(path, given.sha256.as_deref()).map(Some)
    }

    fn own_or_local(&self) -> Result<Option<Chosen>, String> {
        let chosen = |text: &str, source: &str, name: &str| {
            let profile = Profile::from_toml(text).map_err(|e| format!("{name}: {e}"))?;
            Ok(Some(Chosen { profile, used: ProfileUsed { source: source.into(), sha256: sha256_of(text) } }))
        };
        if let Some(text) = forjen_static::safe::read_text(&self.root, PROFILE_FILE, forjen_static::safe::MAX_FILE_BYTES) {
            return chosen(&text, "repository", PROFILE_FILE);
        }
        let path = self.local_profile_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => chosen(&text, "local", &path.display().to_string()),
            Err(_) => Ok(None),
        }
    }

    /// Where the profile of local mode lives: beside the repository's git data, shared by its worktrees
    /// and outside all of them.
    pub fn local_profile_path(&self) -> PathBuf {
        self.repo_state().join(PROFILE_FILE)
    }

    pub fn local_profile(&self) -> Result<Option<Profile>, String> {
        let path = self.local_profile_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => Profile::from_toml(&text).map(Some).map_err(|e| format!("{}: {e}", path.display())),
            Err(_) => Ok(None),
        }
    }

    pub fn lock(&self) -> Result<Option<forjen_contract::lock::Lock>, String> {
        match forjen_static::safe::read_text(&self.root, LOCK_FILE, forjen_static::safe::MAX_FILE_BYTES) {
            Some(text) => forjen_contract::lock::Lock::from_json(&text).map(Some).map_err(|e| format!("{LOCK_FILE}: {e}")),
            None => Ok(None),
        }
    }

    /// The record of what FORJEN changed in this working tree, newest last.
    pub fn journal_dir(&self) -> PathBuf {
        let id = forjen_static::packs::sha256_hex(self.root.to_string_lossy().as_bytes());
        self.repo_state().join("journal").join(&id[..12])
    }

    /// State shared by every worktree of the repository: evidence, certifications, journals.
    pub fn repo_state(&self) -> PathBuf {
        match self.repo.as_ref().and_then(Repo::common_dir) {
            Some(common) => common.join("forjen"),
            None => self.root.join(".forjen"),
        }
    }

    /// The repository's name, the same from each of its worktrees: the directory that holds its git data,
    /// or the working directory outside git.
    pub fn repo_name(&self) -> String {
        let common = self.repo.as_ref().and_then(Repo::common_dir);
        let dir = match common {
            Some(common) if common.file_name().is_some_and(|n| n == ".git") => common.parent().map(Path::to_path_buf),
            Some(common) => Some(common),
            None => Some(self.root.clone()),
        };
        dir.and_then(|d| d.file_name().map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())).unwrap_or_default()
    }

    pub fn repo_id(&self) -> String {
        self.repo.as_ref().and_then(Repo::common_dir).unwrap_or_else(|| self.root.clone()).to_string_lossy().into_owned()
    }
}

/// The queue of this machine: the engine's ledger, its logs and its settings. It is not placed by
/// `FORJEN_HOME`: every process of the machine must find the same one (`forjen_engine::authority`).
pub fn queue() -> Result<forjen_engine::authority::Authority, String> {
    forjen_engine::authority::resolve()
}

static ORGANIZATION: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// The organization this command works for, once `activate` has run: none, or one name.
pub fn organization() -> Option<&'static str> {
    ORGANIZATION.get().and_then(|org| org.as_deref())
}

/// The organization a repository's profile names, if any. A profile that cannot be read names none.
pub fn profile_org(ctx: &Ctx) -> Option<String> {
    ctx.profile().ok().flatten().and_then(|p| p.harness.org)
}

/// Where the active organization comes from (D3): `FORJEN_ORG`, the current repository's profile
/// `[harness] org`, the harness root's `harness.toml`. Two that disagree are `Err`: nothing is judged.
pub fn resolve_organization(ctx: &Ctx) -> Result<Option<String>, String> {
    let mut named: Vec<(&str, String)> = Vec::new();
    if let Some(value) = std::env::var_os("FORJEN_ORG") {
        let value = value.to_string_lossy().into_owned();
        forjen_contract::harness::check_org("FORJEN_ORG", &value)?;
        named.push(("FORJEN_ORG", value));
    }
    if let Some(org) = profile_org(ctx) {
        named.push((PROFILE_FILE, org));
    }
    if let Some(manifest) = harness_manifest(&ctx.root)? {
        named.push(("harness.toml", manifest.org));
    }
    // A harness root is the top level of its repository: one in a subdirectory would silently leave the
    // organization's namespace for the global one.
    if ctx.cwd != ctx.root && harness_manifest(&ctx.cwd)?.is_some() {
        return Err(not_the_top_level(&ctx.cwd, &ctx.root));
    }
    if let Some((first_source, first)) = named.first()
        && let Some((source, other)) = named.iter().find(|(_, org)| org != first)
    {
        return Err(format!(
            "{first_source} names the organization {first} and {source} names {other}: one command works for one organization. Nothing was read or written"
        ));
    }
    Ok(named.into_iter().next().map(|(_, org)| org))
}

/// Why a harness root cannot be a subdirectory of a repository.
pub fn not_the_top_level(dir: &Path, top: &Path) -> String {
    format!(
        "{} is inside the git repository {} but is not its top level: a harness root must be the top level of its repository (or a directory that is in none). Nothing was read or written",
        dir.display(),
        top.display()
    )
}

/// The `harness.toml` of `dir` when it is FORJEN's. One that is not TOML, or has no top-level `org`, belongs to
/// another tool and names no organization. One that has `org` is FORJEN's: if it then cannot be read as the
/// manifest, that is an error naming the file, never a namespace silently left.
pub fn harness_manifest(dir: &Path) -> Result<Option<forjen_contract::harness::HarnessManifest>, String> {
    let Some(text) = forjen_static::safe::read_text(dir, "harness.toml", forjen_static::safe::MAX_FILE_BYTES) else {
        return Ok(None);
    };
    if !toml::from_str::<toml::Table>(&text).is_ok_and(|table| table.contains_key("org") && table.contains_key("schema")) {
        return Ok(None);
    }
    forjen_contract::harness::HarnessManifest::from_toml(&text)
        .map(Some)
        .map_err(|e| format!("{}: {e}. Nothing was read or written", dir.join("harness.toml").display()))
}

/// Resolves and fixes the active organization for the rest of the process.
pub fn activate(ctx: &Ctx) -> Result<(), String> {
    let org = resolve_organization(ctx)?;
    let _ = ORGANIZATION.set(org);
    Ok(())
}

/// State of this user alone, before any organization.
pub fn machine_home() -> PathBuf {
    if let Some(dir) = std::env::var_os("FORJEN_HOME") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(dir).join("forjen");
    }
    let user = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    user.join(".local").join("state").join("forjen")
}

/// State of this user alone: trust decisions, local packs, pack history and the lab. With an organization
/// active it is that organization's namespace, `orgs/<org>/`: nothing is read from or copied to another.
pub fn home() -> PathBuf {
    match organization() {
        Some(org) => machine_home().join("orgs").join(org),
        None => machine_home(),
    }
}

fn epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Civil date of a count of days since 1970-01-01 (proleptic Gregorian calendar).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Today in UTC, as `YYYY-MM-DD`. `FORJEN_TODAY` overrides it, for reproducible runs.
/// The date was given from outside (`FORJEN_TODAY`): what is judged with it is a reproduction, not a
/// verification of today.
pub fn today_is_given() -> bool {
    std::env::var_os("FORJEN_TODAY").is_some()
}

pub fn today() -> String {
    if let Ok(fixed) = std::env::var("FORJEN_TODAY") {
        return fixed;
    }
    let (year, month, day) = civil((epoch() / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn now() -> String {
    stamp(epoch() as f64)
}

/// A moment given in Unix seconds, in UTC.
pub fn stamp(at: f64) -> String {
    let seconds = at.max(0.0) as u64;
    let (year, month, day) = civil((seconds / 86_400) as i64);
    let rest = seconds % 86_400;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        assert_eq!(civil(20_454), (2026, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
    }
}
