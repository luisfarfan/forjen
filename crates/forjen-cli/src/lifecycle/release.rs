//! FORJEN's releases on GitHub, read with `curl`: the latest version (cached for an hour), and the assets
//! of one version with their checksums.
//!
//! `FORJEN_RELEASE_API` (default `https://api.github.com/repos/luisfarfan/forjen/releases`) and
//! `FORJEN_RELEASE_DOWNLOAD` (default `https://github.com/luisfarfan/forjen/releases/download`) point at
//! another copy of the releases, a mirror or a directory (`file://`).

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use forjen_contract::lifecycle::Version;

use crate::context;

pub const REPO: &str = "luisfarfan/forjen";
const API: &str = "https://api.github.com/repos/luisfarfan/forjen/releases";
const DOWNLOAD: &str = "https://github.com/luisfarfan/forjen/releases/download";
/// How long a looked-up latest release is believed.
const CACHE_SECONDS: u64 = 3600;
/// How long the lookup of the latest release may take.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(3);

/// Why a URL could not be read.
#[derive(Debug)]
pub enum Fetch {
    /// No network, no name resolution, or no answer in time.
    Offline(String),
    /// The server answered that it is not there.
    Missing(String),
    Failed(String),
}

impl Fetch {
    pub fn into_message(self) -> String {
        match self {
            Fetch::Offline(why) | Fetch::Missing(why) | Fetch::Failed(why) => why,
        }
    }
}

fn api() -> String {
    std::env::var("FORJEN_RELEASE_API").unwrap_or_else(|_| API.to_string()).trim_end_matches('/').to_string()
}

fn download() -> String {
    std::env::var("FORJEN_RELEASE_DOWNLOAD").unwrap_or_else(|_| DOWNLOAD.to_string()).trim_end_matches('/').to_string()
}

/// Reads `url` with curl into `out` (or returns the body). `GITHUB_TOKEN` goes to GitHub's API only, and
/// through standard input: never on a command line another user could read.
fn curl(url: &str, out: Option<&Path>, limit: Duration) -> Result<Vec<u8>, Fetch> {
    let secs = limit.as_secs().max(1).to_string();
    let mut command = Command::new("curl");
    command.args(["-fsSL", "--proto", "=https,file", "--connect-timeout", &secs, "--max-time", &secs, "-H", "@-"]);
    if let Some(out) = out {
        command.arg("-o").arg(out);
    }
    let token = std::env::var("GITHUB_TOKEN").ok().filter(|t| !t.is_empty() && url.starts_with("https://api.github.com/"));
    let headers = match token {
        Some(token) => format!("Accept: application/vnd.github+json\nAuthorization: Bearer {token}\n"),
        None => "Accept: application/vnd.github+json\n".to_string(),
    };
    let mut child = command
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Fetch::Failed(format!("curl: {e} (FORJEN reads releases with curl: install it)")))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(headers.as_bytes());
    }
    let done = child.wait_with_output().map_err(|e| Fetch::Failed(format!("curl: {e}")))?;
    let said = String::from_utf8_lossy(&done.stderr).trim().to_string();
    let why = || format!("{url}: {said}");
    // curl reports an HTTP 404 as 22, or as 56 over HTTP/2 after a redirect: the status it prints decides.
    if done.status.code() != Some(0) && (said.contains("returned error: 404") || said.contains("returned error: 410")) {
        return Err(Fetch::Missing(why()));
    }
    match done.status.code() {
        Some(0) => Ok(done.stdout),
        Some(5 | 6 | 7 | 28 | 35 | 56) => Err(Fetch::Offline(why())),
        Some(22 | 37) => Err(Fetch::Missing(why())),
        _ => Err(Fetch::Failed(why())),
    }
}

/// The latest published release, from the API: its tag without the `v`.
fn latest_online() -> Result<String, Fetch> {
    let body = curl(&format!("{}/latest", api()), None, CHECK_TIMEOUT)?;
    let value: serde_json::Value = serde_json::from_slice(&body).map_err(|e| Fetch::Failed(format!("the latest release is not JSON: {e}")))?;
    let tag = value.get("tag_name").and_then(|t| t.as_str()).ok_or_else(|| Fetch::Failed("the latest release names no tag_name".into()))?;
    let version = tag.trim_start_matches('v');
    Version::parse(version).ok_or_else(|| Fetch::Failed(format!("the latest release's tag {tag:?} is not a version")))?;
    Ok(version.to_string())
}

fn cache_file() -> std::path::PathBuf {
    context::machine_home().join("self-check.json")
}

fn epoch() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The latest release, the moment it was looked up (Unix seconds), and whether it came from the cache.
pub fn latest(refresh: bool) -> Result<(String, u64, bool), Fetch> {
    let source = api();
    if !refresh && let Some(cached) = std::fs::read(cache_file()).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()) {
        let at = cached.get("checked_at").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let same = cached.get("source").and_then(|s| s.as_str()) == Some(source.as_str());
        if let (true, Some(latest)) = (same && epoch().saturating_sub(at) < CACHE_SECONDS, cached.get("latest").and_then(|l| l.as_str())) {
            return Ok((latest.to_string(), at, true));
        }
    }
    let latest = latest_online()?;
    let at = epoch();
    let record = serde_json::json!({ "latest": latest, "checked_at": at, "source": source });
    // A cache that cannot be written costs the next call a request, nothing else.
    let _ = std::fs::create_dir_all(context::machine_home());
    let _ = crate::materialize::write_atomic(&cache_file(), record.to_string().as_bytes());
    Ok((latest, at, false))
}

/// The target triple release assets are built for, on this machine.
pub fn target() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        (os, arch) => Err(format!("no release is built for {os} {arch}: build from source (cargo install --locked --path crates/forjen-cli)")),
    }
}

/// The archive of `version` for `target`, as the release workflow names it.
pub fn archive_name(version: &str, target: &str) -> String {
    format!("forjen-v{version}-{target}.tar.gz")
}

/// Downloads one asset of a release into `out`.
pub fn fetch_asset(version: &str, name: &str, out: &Path) -> Result<(), Fetch> {
    curl(&format!("{}/v{version}/{name}", download()), Some(out), Duration::from_secs(300)).map(|_| ())
}

/// The SHA-256 the release publishes for `archive`: from `SHA256SUMS`, or, for releases before 0.7.0
/// that have none, from the archive's own `.sha256`.
pub fn published_sha256(version: &str, archive: &str, work: &Path) -> Result<String, String> {
    let sums = work.join("SHA256SUMS");
    let text = match fetch_asset(version, "SHA256SUMS", &sums) {
        Ok(()) => std::fs::read_to_string(&sums).map_err(|e| e.to_string())?,
        Err(Fetch::Missing(_)) => {
            let own = work.join(format!("{archive}.sha256"));
            fetch_asset(version, &format!("{archive}.sha256"), &own)
                .map_err(|e| format!("release v{version} publishes neither SHA256SUMS nor {archive}.sha256: {}", e.into_message()))?;
            std::fs::read_to_string(&own).map_err(|e| e.to_string())?
        }
        Err(other) => return Err(other.into_message()),
    };
    sum_for(&text, archive).ok_or_else(|| format!("the checksums of release v{version} do not name {archive}: nothing was installed"))
}

/// The hash a `sha256sum`/`shasum` listing gives `name`.
pub fn sum_for(listing: &str, name: &str) -> Option<String> {
    listing.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        let file = file.rsplit('/').next().unwrap_or(file);
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer).map_err(|e| format!("{}: {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_gives_the_hash_of_exactly_the_file_named() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let listing = format!("{a}  forjen-v0.6.0-aarch64-apple-darwin.tar.gz\n{b} *dist/forjen-v0.6.0-x86_64-unknown-linux-gnu.tar.gz\n");
        assert_eq!(sum_for(&listing, "forjen-v0.6.0-aarch64-apple-darwin.tar.gz"), Some(a));
        assert_eq!(sum_for(&listing, "forjen-v0.6.0-x86_64-unknown-linux-gnu.tar.gz"), Some("b".repeat(64)));
        assert_eq!(sum_for(&listing, "forjen-v0.6.0-aarch64-unknown-linux-gnu.tar.gz"), None);
        assert_eq!(sum_for("xyz  forjen.tar.gz\n", "forjen.tar.gz"), None, "not a hash");
    }

    #[test]
    fn archives_are_named_as_the_release_workflow_names_them() {
        assert_eq!(archive_name("0.6.0", "aarch64-apple-darwin"), "forjen-v0.6.0-aarch64-apple-darwin.tar.gz");
    }
}
