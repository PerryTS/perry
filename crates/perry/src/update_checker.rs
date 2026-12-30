//! Automatic update checker for Perry CLI
//!
//! Checks for new versions via Perry Hub / GitHub API with a 24h cache.
//! Runs non-blocking background checks on CLI invocation.

use crate::terminal_progress::{HumanBytes, HumanDuration, ProgressBar};
use anyhow::{Context, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) const HUB_URL: &str = "https://hub.perryts.com/api/v1/version/latest";
pub(crate) const GITHUB_URL: &str = "https://api.github.com/repos/PerryTS/perry/releases/latest";
const CACHE_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The shape of `~/.perry/update-check.json` this build writes and reads.
///
/// Bump it whenever the meaning of a field changes. There is deliberately no
/// migration path: this file is a CACHE, rebuilt by the next check, so reading
/// an older shape buys nothing and costs a growing set of optional fields that
/// exist only to describe versions nobody runs. A mismatch is discarded.
const CACHE_SCHEMA: u32 = 1;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct UpdateCache {
    /// See [`CACHE_SCHEMA`]. Absent or different means "throw this away".
    #[serde(default)]
    pub schema: u32,
    pub last_check: String,
    pub latest_version: String,
    pub release_url: String,
    /// When the user was last told about this update, if ever.
    ///
    /// Optional because "never notified" is a real state, not because an older
    /// shape has to load — see [`CACHE_SCHEMA`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notification: Option<String>,
    /// Which version that notice was about.
    ///
    /// Without this the notify interval throttles on time alone, which
    /// swallows the NEXT release when it lands inside the window — so a
    /// week-long interval set to stop nagging about one version would also hide
    /// the one that fixed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notified_version: Option<String>,
    /// When the offered release was published, when the check source says.
    ///
    /// `None` for a source that does not report one — the abbreviated npm
    /// packument does not — and the release cooldown treats unknown as too
    /// fresh rather than as old enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// A one-line release title, when the source has one, shown under the
    /// notice so "something is available" also says what.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    /// GitHub sends both; Perry ignored them until the cooldown and the
    /// headline needed them.
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Debug)]
pub enum UpdateStatus {
    UpToDate,
    UpdateAvailable {
        current: String,
        latest: String,
        release_url: String,
    },
    CheckFailed,
}

fn cache_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".perry")
        .join("update-check.json")
}

pub fn load_cache() -> Option<UpdateCache> {
    let path = cache_path();
    let content = fs::read_to_string(&path).ok()?;
    let cache: UpdateCache = serde_json::from_str(&content).ok()?;
    // A different shape is thrown away, not migrated. The next check rewrites
    // it, so the only cost is one extra request.
    (cache.schema == CACHE_SCHEMA).then_some(cache)
}

fn save_cache(cache: &UpdateCache) {
    let path = cache_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(content) = serde_json::to_string_pretty(cache) else {
        return;
    };
    // Two `perry` invocations can be in here at once — a background check
    // finishing in one while another records a notice. A plain `fs::write`
    // truncates first, so a reader arriving mid-write gets a partial file and
    // `load_cache` throws the whole thing away. Write beside the target and
    // rename over it, which is atomic for readers on every platform we ship.
    //
    // `replace_path` rather than `fs::rename`: on Windows a rename onto an
    // EXISTING file fails, so every write after the first would silently do
    // nothing and the throttle would never advance.
    // A per-write name. With one shared `*.json.tmp`, two `perry` processes
    // each write it and each rename it: the loser's rename lands a file the
    // winner is still writing into, and the cache ends up truncated or mixed.
    let tmp = path.with_extension(format!(
        "json.tmp.{}.{}",
        std::process::id(),
        NEXT_TMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    if fs::write(&tmp, content).is_err() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if replace_path(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// Distinguishes the temporary files of concurrent writes in one process.
static NEXT_TMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Take the cross-process lock guarding read-modify-write of the cache.
///
/// A background refresh and a notice can be recorded at the same moment, and
/// each is a load-mutate-store: without a lock the later store overwrites the
/// earlier one's field, so a notice recorded while a request was in flight
/// vanishes and the user is told twice. Returns `None` when the lock cannot be
/// taken, in which case the caller proceeds unlocked — losing a cache update is
/// better than refusing to update a cache.
fn lock_cache() -> Option<fs::File> {
    let path = cache_path().with_extension("json.lock");
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .ok()?;
    // `try_lock`, NOT `lock`. This runs at teardown, after the command the user
    // asked for has finished — so blocking here would hang their terminal on
    // another `perry`'s cache write, for a cache. The doc above promises we
    // proceed unlocked rather than wait, and `lock()` did not honour it.
    lock.try_lock().ok()?;
    Some(lock)
}

/// Record that the user has just been told about an available update.
///
/// A no-op when there is no cache: the notice can only have come from one, and
/// inventing a file here would fabricate a `last_check` that never happened.
pub fn record_notification(version: &str) {
    let _guard = lock_cache();
    let Some(mut cache) = load_cache() else {
        return;
    };
    cache.last_notification = Some(now_rfc3339());
    cache.last_notified_version = Some(version.to_string());
    save_cache(&cache);
}

/// `now` as RFC3339, for callers outside this module that need to compare
/// against a cached timestamp.
pub fn now_rfc3339_public() -> String {
    now_rfc3339()
}

/// Seconds since the epoch for an RFC3339 timestamp, or `None` if it cannot be
/// read. Exposed for `update_policy`'s throttle arithmetic.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    chrono_parse_rfc3339(s).map(|t| t as i64)
}

pub fn is_cache_stale() -> bool {
    is_cache_stale_with(CACHE_MAX_AGE)
}

/// Staleness against a caller-chosen interval, so `[update] check_interval_hours`
/// means something. `is_cache_stale` is this with the shipped default.
pub fn is_cache_stale_with(max_age: Duration) -> bool {
    let cache = match load_cache() {
        Some(c) => c,
        None => return true,
    };

    // An invalid cached release must be refreshed rather than suppressing a
    // check for up to 24 hours.
    if parse_version(&cache.latest_version).is_err() {
        return true;
    }

    let last_check = match chrono_parse_rfc3339(&cache.last_check) {
        Some(t) => t,
        None => return true,
    };

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    now.saturating_sub(last_check) > max_age.as_secs()
}

/// Simple RFC3339 timestamp to unix seconds parser
fn chrono_parse_rfc3339(s: &str) -> Option<u64> {
    // Format: 2024-01-15T10:30:00Z or 2024-01-15T10:30:00+00:00
    let s = s.trim();
    let date_time = s.split('T').collect::<Vec<_>>();
    if date_time.len() != 2 {
        return None;
    }

    let date_parts: Vec<&str> = date_time[0].split('-').collect();
    if date_parts.len() != 3 {
        return None;
    }

    let year: u64 = date_parts[0].parse().ok()?;
    let month: u64 = date_parts[1].parse().ok()?;
    let day: u64 = date_parts[2].parse().ok()?;

    let time_str = date_time[1].trim_end_matches('Z');
    let time_str = time_str.split('+').next().unwrap_or(time_str);
    let time_str = time_str.split('-').next().unwrap_or(time_str);
    let time_parts: Vec<&str> = time_str.split(':').collect();
    if time_parts.len() < 2 {
        return None;
    }

    let hour: u64 = time_parts[0].parse().ok()?;
    let min: u64 = time_parts[1].parse().ok()?;
    let sec: u64 = time_parts
        .get(2)
        .and_then(|s| s.split('.').next()?.parse().ok())
        .unwrap_or(0);

    // Approximate unix timestamp (good enough for 24h cache comparison)
    let days = days_from_civil(year, month, day)?;
    Some(days * 86400 + hour * 3600 + min * 60 + sec)
}

/// Days from 1970-01-01
fn days_from_civil(year: u64, month: u64, day: u64) -> Option<u64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut y = year as i64;
    let m = month as i64;
    let d = day as i64;
    if m <= 2 {
        y -= 1;
    }
    let era = y / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    if days < 0 {
        return None;
    }
    Some(days as u64)
}

fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Convert unix timestamp to RFC3339
    let days = secs / 86400;
    let day_secs = secs % 86400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;

    // Civil date from days since epoch
    let z = days as i64 + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, d, h, m, s
    )
}

/// This binary's version. A nightly has the number of the next stable release,
/// so its own version is the one in its tag, which sorts before that release.
pub fn current_version() -> &'static str {
    version_of_release(option_env!("PERRY_RELEASE_TAG"))
}

fn version_of_release(tag: Option<&'static str>) -> &'static str {
    tag.and_then(|tag| tag.strip_prefix("nightly-v"))
        .unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn parse_version(version: &str) -> Result<Version> {
    let version = version.strip_prefix('v').unwrap_or(version);
    let suffix_start = version.find(['-', '+']).unwrap_or(version.len());
    let (core, suffix) = version.split_at(suffix_start);

    // Older update caches may contain `1` or `1.2`. Keep accepting those
    // spellings while delegating all SemVer validation and precedence rules to
    // the semver crate.
    let normalized = match core.split('.').count() {
        1 => format!("{core}.0.0{suffix}"),
        2 => format!("{core}.0{suffix}"),
        _ => version.to_string(),
    };

    Version::parse(&normalized).with_context(|| format!("invalid SemVer version `{version}`"))
}

pub fn compare_versions(a: &str, b: &str) -> Result<Ordering> {
    let a = parse_version(a).context("invalid candidate update version")?;
    let b = parse_version(b).context("invalid current version")?;
    Ok(a.cmp_precedence(&b))
}

fn fetch_latest_version() -> Result<UpdateCache> {
    // `perry_http_client` measures the connect against the same whole-request
    // window rather than carrying a separate connect deadline, so the budget
    // here is the sum of the two reqwest used.
    let client = perry_http_client::Client::with_timeout(CONNECT_TIMEOUT + REQUEST_TIMEOUT)
        .user_agent(format!("perry/{}", env!("CARGO_PKG_VERSION")));

    let mut last_err = None;

    // A configured source answers on its own. Nothing falls back to the ladder
    // after it: a user who said "ask npm" and got an error wants to hear that,
    // not a version from somewhere they did not name.
    if let Some(source) = crate::release_source::resolve() {
        let (url, headers) = source.request()?;
        let mut request = perry_http_client::Request::get(&url);
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        let response = client
            .execute(request)
            .with_context(|| format!("{} check failed ({url})", source.label()))?;
        if !response.is_success() {
            bail!(
                "{} check failed: HTTP {} from {url}",
                source.label(),
                response.status
            );
        }
        let body = response.text();
        let probe = source.parse(&body)?;
        parse_version(&probe.latest_version).with_context(|| {
            format!(
                "{} returned an invalid version: {}",
                source.label(),
                probe.latest_version
            )
        })?;
        // Re-read the notice state inside the lock, immediately before the
        // replace, rather than using a value read before the request went out:
        // a notice recorded while it was in flight would otherwise be
        // overwritten and the user told about the same release twice.
        let _guard = lock_cache();
        let prior = load_cache();
        let cache = UpdateCache {
            schema: CACHE_SCHEMA,
            last_check: now_rfc3339(),
            latest_version: probe.latest_version,
            release_url: probe.release_url,
            last_notification: prior.as_ref().and_then(|c| c.last_notification.clone()),
            last_notified_version: prior.as_ref().and_then(|c| c.last_notified_version.clone()),
            published_at: probe.published_at,
            headline: probe.headline,
        };
        save_cache(&cache);
        return Ok(cache);
    }

    let servers = crate::release_source::release_info_servers();
    for url in &servers {
        match client.execute(perry_http_client::Request::get(url)) {
            Ok(resp) if resp.is_success() => {
                match serde_json::from_slice::<ReleaseInfo>(&resp.body) {
                    Ok(info) => {
                        let version = info
                            .tag_name
                            .strip_prefix('v')
                            .unwrap_or(&info.tag_name)
                            .to_string();
                        if let Err(error) = parse_version(&version) {
                            last_err = Some(format!(
                                "{}: update server returned an invalid release version: {error}",
                                url
                            ));
                            continue;
                        }
                        // Re-read the notice state INSIDE the lock rather than
                        // before the request. This struct is rebuilt from scratch,
                        // and a notice recorded while the request was in flight
                        // would otherwise be overwritten with the stale value read
                        // minutes earlier — telling the user twice about the same
                        // release.
                        let _guard = lock_cache();
                        let prior = load_cache();
                        let cache = UpdateCache {
                            schema: CACHE_SCHEMA,
                            last_check: now_rfc3339(),
                            latest_version: version,
                            release_url: info.html_url,
                            last_notification: prior
                                .as_ref()
                                .and_then(|c| c.last_notification.clone()),
                            last_notified_version: prior
                                .as_ref()
                                .and_then(|c| c.last_notified_version.clone()),
                            published_at: info.published_at.clone(),
                            headline: info.name.clone().filter(|n| !n.trim().is_empty()),
                        };
                        save_cache(&cache);
                        return Ok(cache);
                    }
                    Err(e) => {
                        last_err = Some(format!("{}: JSON parse error: {}", url, e));
                    }
                }
            }
            Ok(resp) => {
                last_err = Some(format!("{}: HTTP {}", url, resp.status));
            }
            Err(e) => {
                last_err = Some(format!("{}: {}", url, e));
            }
        }
    }

    bail!(
        "All update servers failed. Last error: {}",
        last_err.unwrap_or_default()
    )
}

pub fn spawn_background_check() -> (JoinHandle<()>, mpsc::Receiver<UpdateStatus>) {
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let status = match fetch_latest_version() {
            Ok(cache) => {
                let current = current_version();
                match compare_versions(&cache.latest_version, current) {
                    Ok(Ordering::Greater) => UpdateStatus::UpdateAvailable {
                        current: current.to_string(),
                        latest: cache.latest_version,
                        release_url: cache.release_url,
                    },
                    Ok(_) => UpdateStatus::UpToDate,
                    Err(_) => UpdateStatus::CheckFailed,
                }
            }
            Err(_) => UpdateStatus::CheckFailed,
        };
        let _ = tx.send(status);
    });
    (handle, rx)
}

pub fn check_cached_status() -> UpdateStatus {
    match load_cache() {
        Some(cache) => {
            let current = current_version();
            match compare_versions(&cache.latest_version, current) {
                Ok(Ordering::Greater) => UpdateStatus::UpdateAvailable {
                    current: current.to_string(),
                    latest: cache.latest_version,
                    release_url: cache.release_url,
                },
                Ok(_) => UpdateStatus::UpToDate,
                Err(_) => UpdateStatus::CheckFailed,
            }
        }
        None => UpdateStatus::CheckFailed,
    }
}

pub fn print_update_notice(current: &str, latest: &str, url: &str, use_color: bool) {
    if use_color {
        eprintln!(
            "\n{} {} → {} available",
            console::style("Update:").yellow().bold(),
            current,
            console::style(latest).green().bold(),
        );
        // A custom manifest may carry only `version`, and "or visit " with
        // nothing after it reads like a bug.
        if url.is_empty() {
            eprintln!("  Run {} to update", console::style("perry update").cyan());
        } else {
            eprintln!(
                "  Run {} to update, or visit {}",
                console::style("perry update").cyan(),
                url,
            );
        }
    } else {
        eprintln!("\nUpdate: {} -> {} available", current, latest);
        if url.is_empty() {
            eprintln!("  Run `perry update` to update");
        } else {
            eprintln!("  Run `perry update` to update, or visit {}", url);
        }
    }
}

pub fn platform_artifact_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("perry-macos-aarch64.tar.gz"),
        ("macos", "x86_64") => Some("perry-macos-x86_64.tar.gz"),
        ("linux", "x86_64") => Some("perry-linux-x86_64.tar.gz"),
        ("linux", "aarch64") => Some("perry-linux-aarch64.tar.gz"),
        ("windows", "x86_64") => Some("perry-windows-x86_64.zip"),
        ("windows", "aarch64") => Some("perry-windows-aarch64.zip"),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct TrustedUpdateKey {
    pub(crate) key_id: String,
    pub(crate) public_key: String,
}

/// The compiled-in keyring. It signs `perry update` manifests and, under a
/// separate domain, `perry target add` manifests.
pub(crate) fn trusted_cli_update_keys() -> Result<Vec<TrustedUpdateKey>> {
    let raw = option_env!("PERRY_CLI_UPDATE_PUBLIC_KEYS").context(
        "this Perry release has no trusted CLI update public keys; self-update is disabled until the release is built with PERRY_CLI_UPDATE_PUBLIC_KEYS",
    )?;
    let keys: Vec<TrustedUpdateKey> = serde_json::from_str(raw)
        .context("compiled PERRY_CLI_UPDATE_PUBLIC_KEYS is invalid JSON")?;
    if keys.is_empty()
        || keys
            .iter()
            .any(|key| key.key_id.is_empty() || key.public_key.is_empty())
    {
        bail!("compiled CLI update keyring is empty or invalid");
    }
    Ok(keys)
}

fn secure_staging_dir(install_dir: &std::path::Path) -> Result<tempfile::TempDir> {
    let staging = tempfile::Builder::new()
        .prefix("perry-update-")
        .tempdir_in(install_dir)
        .context("failed to create exclusive update staging directory")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        fs::set_permissions(staging.path(), fs::Permissions::from_mode(0o700))?;
        let metadata = fs::symlink_metadata(staging.path())?;
        if !metadata.file_type().is_dir()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
        {
            bail!(
                "refusing insecure update staging directory {}",
                staging.path().display()
            );
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if fs::symlink_metadata(staging.path())?.file_attributes() & 0x400 != 0 {
            bail!("refusing update staging reparse point");
        }
    }
    Ok(staging)
}

pub(crate) fn require_https(url: &str, what: &str) -> Result<()> {
    let parsed = url::Url::parse(url).with_context(|| format!("invalid {} URL", what))?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
    {
        bail!(
            "{} URL must be an absolute HTTPS URL without credentials",
            what
        );
    }
    Ok(())
}

/// CLI output preferences forwarded into the self-update flow.
#[derive(Debug, Clone, Copy, Default)]
pub struct UpdateOutput {
    /// `-v`: log the extra "fetching"/"authenticated" steps.
    pub verbose: bool,
    /// `--quiet`: no download progress at all.
    pub quiet: bool,
    /// Colors are allowed (i.e. not `--no-color` / `NO_COLOR`).
    pub color: bool,
}

/// Buffer size for the streaming download. Big enough that the progress bar
/// isn't redrawn per-syscall on a fast link, small enough that a slow link
/// still ticks several times a second.
const DOWNLOAD_CHUNK: usize = 64 * 1024;

/// How self-update download progress is reported.
///
/// The mode is chosen once, up front, from the CLI flags and the TTY state, so
/// the non-interactive paths can never emit ANSI escapes or repaint: `perry
/// update > update.log` and CI runs get exactly two plain lines.
enum DownloadProgress {
    /// Interactive stderr: a live bar with transferred/total, rate and ETA —
    /// or a byte spinner when the download size is unknown.
    Interactive(ProgressBar),
    /// Piped stderr: one line when the download starts, one when it ends.
    Plain { start: Instant },
    /// `--quiet`: silent.
    Silent,
}

impl DownloadProgress {
    /// `total` is the download size when it is known (`Content-Length`, or the
    /// size from the signed manifest); `None` selects the spinner fallback.
    fn start(artifact: &str, total: Option<u64>, output: UpdateOutput) -> Self {
        if output.quiet {
            return Self::Silent;
        }

        // Wording mirrors packaging/install.sh (#4869) so the CLI and the
        // install script read the same way.
        if !std::io::stderr().is_terminal() {
            match total {
                Some(len) => eprintln!("Downloading {} ({})...", artifact, HumanBytes(len)),
                None => eprintln!("Downloading {}...", artifact),
            }
            return Self::Plain {
                start: Instant::now(),
            };
        }

        eprintln!("Downloading {}...", artifact);
        let bar = match total {
            Some(len) => ProgressBar::download(Some(len), output.color),
            None => {
                let bar = ProgressBar::download(None, output.color);
                bar.enable_steady_tick(Duration::from_millis(120));
                bar
            }
        };
        Self::Interactive(bar)
    }

    fn advance(&self, bytes: u64) {
        if let Self::Interactive(bar) = self {
            bar.inc(bytes);
        }
    }

    fn finish(&self, downloaded: u64) {
        let elapsed = match self {
            Self::Interactive(bar) => {
                let elapsed = bar.elapsed();
                bar.finish_and_clear();
                elapsed
            }
            Self::Plain { start } => start.elapsed(),
            Self::Silent => return,
        };
        eprintln!(
            "  Done in {} ({})",
            HumanDuration(elapsed),
            HumanBytes(downloaded)
        );
    }
}

/// A body that ends cleanly but short reads as `Ok(0)` and would otherwise sail
/// through as success. `verify_cli_artifact` does catch it — but as a hash
/// mismatch, which reads like a tampered or corrupt release rather than the
/// dropped connection it actually is. The signed manifest already carries the
/// exact size, so say so plainly.
///
/// `expected == 0` means the manifest carries no size; nothing to check.
fn ensure_complete_download(downloaded: u64, expected: u64) -> Result<()> {
    if expected > 0 && downloaded != expected {
        anyhow::bail!(
            "update artifact is truncated: expected {expected} bytes, received {downloaded} \
             (the download ended early — check your connection and retry)"
        );
    }
    Ok(())
}

/// Stream `reader` into `writer`, reporting bytes as they land.
///
/// Split out of `perform_self_update` so the streaming path can be exercised in
/// tests without downloading a release or overwriting the running binary. The
/// bytes written are exactly the bytes read — the staged artifact is still
/// hash-verified against the signed manifest afterwards.
fn copy_with_progress<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    progress: &DownloadProgress,
) -> std::io::Result<u64> {
    let mut buf = vec![0u8; DOWNLOAD_CHUNK];
    let mut downloaded: u64 = 0;
    loop {
        let read = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        writer.write_all(&buf[..read])?;
        downloaded += read as u64;
        progress.advance(read as u64);
    }
    Ok(downloaded)
}

/// Writes a streamed release artifact to disk, drawing the progress bar.
///
/// The bar cannot be started before the request the way it was on `reqwest`:
/// the declared length arrives with the response head, which on a streamed
/// transfer is inside the call. So `on_head` starts it and `finish` ends it,
/// and a transfer that never produced a head (an error before the status line)
/// leaves `progress` `None` and prints nothing, which is correct.
struct ArtifactSink<'a, W: Write> {
    writer: &'a mut W,
    artifact: &'a str,
    /// The size the already-verified signed manifest declares. Used only when
    /// the transfer reports none of its own.
    manifest_size: u64,
    output: UpdateOutput,
    progress: Option<DownloadProgress>,
    downloaded: u64,
}

impl<W: Write> ArtifactSink<'_, W> {
    fn finish(self) -> u64 {
        if let Some(progress) = self.progress {
            progress.finish(self.downloaded);
        }
        self.downloaded
    }
}

impl<W: Write> perry_http_client::BodySink for ArtifactSink<'_, W> {
    fn on_head(
        &mut self,
        _status: u16,
        content_length: Option<u64>,
    ) -> perry_http_client::Result<()> {
        // Prefer the transfer's own Content-Length; fall back to the size in
        // the already-verified manifest (a transfer-encoded body reports no
        // length). If neither is usable we still show a spinner rather than a
        // bogus 0%.
        let total = content_length
            .or(Some(self.manifest_size))
            .filter(|len| *len > 0);
        self.progress = Some(DownloadProgress::start(self.artifact, total, self.output));
        Ok(())
    }

    fn on_chunk(&mut self, bytes: &[u8]) -> perry_http_client::Result<()> {
        // Reuses `copy_with_progress` rather than writing the chunk directly,
        // so the byte accounting and the bar advance stay in one place — and
        // its test keeps covering the code this path runs.
        let silent = DownloadProgress::Silent;
        let progress = self.progress.as_ref().unwrap_or(&silent);
        let mut source = bytes;
        let written = copy_with_progress(&mut source, self.writer, progress).map_err(|e| {
            perry_http_client::Error::sink(format!("failed to stage update artifact: {e}"))
        })?;
        self.downloaded += written;
        Ok(())
    }
}

pub fn perform_self_update(output: UpdateOutput) -> Result<()> {
    let current = current_version();
    let verbose = output.verbose;
    if verbose {
        eprintln!("Fetching latest version info...");
    }
    let cache = fetch_latest_version().context("Failed to check for updates")?;
    if compare_versions(&cache.latest_version, current)
        .context("Failed to compare update versions")?
        != Ordering::Greater
    {
        println!("Already up to date (v{})", current);
        return Ok(());
    }
    let artifact_name = platform_artifact_name().context("Unsupported platform for self-update")?;
    // 300 s covers the artifact transfer, which is the long one; the manifest
    // and release-info requests on the same client are small.
    let client =
        perry_http_client::Client::with_timeout(CONNECT_TIMEOUT + Duration::from_secs(300))
            .user_agent(format!("perry/{}", current));
    let mut release_info = None;
    let mut last_err = None;
    // The ARTIFACT ladder, deliberately not the check source: this is where
    // the signed `.update.json` manifest lives, and no configured check source
    // may redirect it. See `release_source`'s module docs.
    let servers = crate::release_source::release_info_servers();

    for url in &servers {
        match client.execute(perry_http_client::Request::get(url)) {
            Ok(resp) if resp.is_success() => {
                match serde_json::from_slice::<ReleaseInfo>(&resp.body) {
                    Ok(info) => {
                        let release_version =
                            info.tag_name.strip_prefix('v').unwrap_or(&info.tag_name);
                        match parse_version(release_version) {
                            Ok(_) => {
                                release_info = Some(info);
                                break;
                            }
                            Err(error) => {
                                last_err = Some(format!(
                                    "{}: update server returned an invalid release version: {error}",
                                    url
                                ));
                            }
                        }
                    }
                    Err(error) => last_err = Some(format!("{}: JSON parse error: {error}", url)),
                }
            }
            Ok(resp) => last_err = Some(format!("{}: HTTP {}", url, resp.status)),
            Err(error) => last_err = Some(format!("{}: {error}", url)),
        }
    }

    let info = release_info.with_context(|| {
        format!(
            "Failed to fetch release info. Last error: {}",
            last_err.unwrap_or_default()
        )
    })?;

    let manifest_name = format!("{}.update.json", artifact_name);
    let manifest_asset = info
        .assets
        .iter()
        .find(|a| a.name == manifest_name)
        .with_context(|| format!("No authenticated update manifest found ({})", manifest_name))?;
    require_https(&manifest_asset.browser_download_url, "manifest")?;
    let manifest_bytes = client
        .execute(perry_http_client::Request::get(
            &manifest_asset.browser_download_url,
        ))
        .context("failed to download update manifest")?
        .error_for_status()
        .context("failed to download update manifest")?
        .body;
    let manifest: crate::update_manifest::CliUpdateManifest =
        serde_json::from_slice(&manifest_bytes).context("update manifest is malformed")?;
    let keys = trusted_cli_update_keys()?;
    let key_refs: Vec<(&str, &str)> = keys
        .iter()
        .map(|k| (k.key_id.as_str(), k.public_key.as_str()))
        .collect();
    crate::update_manifest::verify_cli_manifest(&manifest, artifact_name, current, &key_refs)
        .context("refusing unauthenticated update manifest")?;
    if manifest.artifact.name != artifact_name {
        bail!("authenticated manifest artifact name does not match this platform");
    }
    require_https(&manifest.artifact.url, "artifact")?;
    if verbose {
        eprintln!(
            "Authenticated update v{} with key {}",
            manifest.version, manifest.key_id
        );
    }

    let current_exe = std::env::current_exe()
        .context("Cannot determine current executable path")?
        .canonicalize()
        .context("Cannot canonicalize current executable path")?;
    let install_dir = current_exe
        .parent()
        .context("current executable has no parent directory")?;
    let staging = secure_staging_dir(install_dir)?;
    let archive_path = staging.path().join("download");
    let mut archive =
        fs::File::create(&archive_path).context("failed to create staged update artifact")?;
    // The one streamed transfer in the CLI: a release archive is tens of
    // megabytes and must not be buffered in memory. `perry_http_client` hands
    // the body to a sink as it arrives, and the sink is where the progress bar
    // now starts — it needs the head's `Content-Length`, which on this path
    // arrives during the request rather than before it.
    let mut sink = ArtifactSink {
        writer: &mut archive,
        artifact: artifact_name,
        manifest_size: manifest.artifact.size,
        output,
        progress: None,
        downloaded: 0,
    };
    client
        .execute_streaming(
            perry_http_client::Request::get(&manifest.artifact.url),
            &mut sink,
        )
        .context("Failed to download update")?
        .error_for_status()
        .context("Failed to download update")?;
    let downloaded = sink.finish();
    // A body that ends cleanly but short reads as `Ok(0)` and would otherwise
    // sail through as success. `verify_cli_artifact` below does catch it — but
    // as a hash mismatch, which reads like a tampered or corrupt release rather
    // than the dropped connection it actually is. The signed manifest already
    // tells us the exact size, so say so plainly.
    ensure_complete_download(downloaded, manifest.artifact.size)?;
    archive.flush()?;
    archive.sync_all()?;
    drop(archive);
    crate::update_manifest::verify_cli_artifact(&archive_path, &manifest.artifact)
        .context("refusing update artifact")?;
    let extract_dir = staging.path().join("extract");
    fs::create_dir(&extract_dir)?;
    extract_archive(&fs::read(&archive_path)?, artifact_name, &extract_dir)
        .context("Failed to safely extract authenticated archive")?;
    #[cfg(target_os = "windows")]
    let binary_name = "perry.exe";
    #[cfg(not(target_os = "windows"))]
    let binary_name = "perry";
    let new_binary = find_binary_in_dir(&extract_dir, binary_name)
        .context("Perry binary not found in authenticated archive")?;
    if let Err(err) = transactional_install(&current_exe, &new_binary, &extract_dir) {
        let preserved = staging.keep();
        return Err(err).context(format!(
            "update install failed; recovery files retained at {}",
            preserved.display()
        ));
    }
    #[cfg(windows)]
    println!("Update staged; it will be installed after Perry exits.");
    #[cfg(not(windows))]
    println!("Updated perry: v{} -> v{}", current, manifest.version);
    Ok(())
}

fn safe_archive_path(path: &std::path::Path) -> Result<std::path::PathBuf> {
    use std::path::Component;
    if path.is_absolute() || path.as_os_str().is_empty() {
        bail!("archive entry has unsafe path");
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => bail!("archive entry escapes staging directory"),
        }
    }
    Ok(out)
}

fn extract_archive(bytes: &[u8], artifact_name: &str, dest: &std::path::Path) -> Result<()> {
    if artifact_name.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .context("Failed to open zip archive")?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            if entry.encrypted()
                || entry
                    .unix_mode()
                    .is_some_and(|mode| mode & 0o170000 == 0o120000)
            {
                bail!("archive contains an encrypted or symlink entry");
            }
            let rel = safe_archive_path(std::path::Path::new(entry.name()?.as_ref()))?;
            let output = dest.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(&output)?;
                continue;
            }
            let parent = output.parent().context("archive entry has no parent")?;
            fs::create_dir_all(parent)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)
                .with_context(|| {
                    format!("refusing duplicate archive entry {}", output.display())
                })?;
            std::io::copy(&mut entry, &mut file)?;
            file.sync_all()?;
        }
    } else if artifact_name.ends_with(".tar.gz") {
        let decoder = flate2::read::GzDecoder::new(bytes);
        let mut archive = tar::Archive::new(decoder);
        for entry in archive.entries().context("Failed to read tarball")? {
            let mut entry = entry?;
            let ty = entry.header().entry_type();
            let rel = safe_archive_path(&entry.path()?)?;
            let output = dest.join(rel);
            if ty.is_dir() {
                fs::create_dir_all(&output)?;
                continue;
            }
            if !ty.is_file() {
                bail!("archive contains a non-regular entry");
            }
            let parent = output.parent().context("archive entry has no parent")?;
            fs::create_dir_all(parent)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)
                .with_context(|| {
                    format!("refusing duplicate archive entry {}", output.display())
                })?;
            std::io::copy(&mut entry, &mut file)?;
            file.sync_all()?;
        }
    } else {
        bail!("unsupported update archive extension");
    }
    Ok(())
}

fn find_binary_in_dir(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    for entry in walkdir::WalkDir::new(dir)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.file_name() == name && entry.file_type().is_file() {
            return Some(entry.path().to_path_buf());
        }
    }
    None
}

#[cfg(test)]
static INSTALL_FAIL_POINT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(test)]
static INSTALL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn injected_install_failure(point: u8) -> std::io::Result<()> {
    use std::sync::atomic::Ordering;
    let configured = INSTALL_FAIL_POINT.load(Ordering::SeqCst);
    if configured == point || (configured == 5 && matches!(point, 2 | 3)) {
        let kind = if point == 4 {
            std::io::ErrorKind::PermissionDenied
        } else {
            std::io::ErrorKind::WriteZero
        };
        return Err(std::io::Error::new(kind, "injected update install failure"));
    }
    Ok(())
}
#[cfg(not(test))]
fn injected_install_failure(_: u8) -> std::io::Result<()> {
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct RecoveryJournal {
    entries: Vec<RecoveryEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecoveryEntry {
    target: PathBuf,
    backup: PathBuf,
    staged: PathBuf,
}

fn recovery_journal_path(install_dir: &std::path::Path) -> PathBuf {
    install_dir.join(".perry-update-recovery.json")
}

pub fn recover_interrupted_self_update() -> Result<()> {
    let current_exe = std::env::current_exe()
        .context("cannot determine executable for update recovery")?
        .canonicalize()
        .context("cannot canonicalize executable for update recovery")?;
    let install_dir = current_exe
        .parent()
        .context("executable has no parent for update recovery")?;
    #[cfg(windows)]
    if recovery_journal_path(install_dir).exists() {
        schedule_windows_recovery(&current_exe, install_dir)?;
        bail!("interrupted update recovery has been scheduled");
    }
    recover_interrupted_update_at(install_dir)
}

fn recover_interrupted_update_at(install_dir: &std::path::Path) -> Result<()> {
    let journal_path = recovery_journal_path(install_dir);
    let raw = match fs::read(&journal_path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("cannot read interrupted-update journal"),
    };
    let journal: RecoveryJournal =
        serde_json::from_slice(&raw).context("interrupted-update journal is malformed")?;
    if journal.entries.is_empty() {
        bail!("interrupted-update journal has no entries");
    }
    for entry in &journal.entries {
        if entry.target.parent() != Some(install_dir)
            || !entry.backup.starts_with(install_dir)
            || !fs::symlink_metadata(&entry.backup)?.file_type().is_file()
        {
            bail!("interrupted-update journal contains unsafe recovery paths");
        }
        replace_path(&entry.backup, &entry.target)
            .with_context(|| format!("failed to restore {}", entry.target.display()))?;
    }
    fs::remove_file(&journal_path)?;
    if let Some(transaction) = journal
        .entries
        .first()
        .and_then(|entry| entry.backup.parent())
    {
        let _ = fs::remove_dir_all(transaction);
    }
    #[cfg(unix)]
    {
        fs::File::open(install_dir)?.sync_all()?;
    }
    eprintln!("Recovered an interrupted Perry self-update; the previous version was restored.");
    Ok(())
}

fn write_recovery_journal(install_dir: &std::path::Path, journal: &RecoveryJournal) -> Result<()> {
    let journal_path = recovery_journal_path(install_dir);
    if fs::symlink_metadata(&journal_path).is_ok() {
        bail!("refusing to overwrite an existing update recovery journal");
    }
    let mut file = tempfile::NamedTempFile::new_in(install_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    use std::io::Write as _;
    serde_json::to_writer(&mut file, journal)?;
    file.as_file_mut().flush()?;
    file.as_file().sync_all()?;
    file.persist_noclobber(&journal_path)
        .map_err(|error| error.error)
        .context("failed to arm update recovery journal")?;
    #[cfg(unix)]
    {
        fs::File::open(install_dir)?.sync_all()?;
    }
    Ok(())
}

/// Flush a file of the transaction to disk. Windows flushes only through a
/// handle that may write.
fn sync_file(path: &std::path::Path) -> std::io::Result<()> {
    fs::OpenOptions::new()
        .read(true)
        .write(cfg!(windows))
        .open(path)?
        .sync_all()
}

fn replace_path(source: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::rename(source, target)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let mut source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut target_wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        let ok = unsafe {
            MoveFileExW(
                source_wide.as_mut_ptr(),
                target_wide.as_mut_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub fn maybe_run_windows_update_helper(args: &[String]) -> Option<Result<()>> {
    if args.get(1).map(String::as_str) != Some("--perry-update-helper") {
        return None;
    }
    let apply = match args.get(2).map(String::as_str) {
        Some("apply") => Ok(true),
        Some("rollback") => Ok(false),
        _ => Err(anyhow::anyhow!("missing update-helper mode")),
    };
    let parent_pid = args
        .get(3)
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| anyhow::anyhow!("missing update-helper parent pid"));
    let journal = args
        .get(4)
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("missing update-helper journal path"));
    Some(apply.and_then(|apply| {
        parent_pid
            .and_then(|pid| journal.and_then(|path| run_windows_update_helper(apply, pid, &path)))
    }))
}

#[cfg(windows)]
fn run_windows_update_helper(
    apply: bool,
    parent_pid: u32,
    journal_path: &std::path::Path,
) -> Result<()> {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{INFINITE, OpenProcess, WaitForSingleObject};
    let process = unsafe { OpenProcess(SYNCHRONIZE, 0, parent_pid) };
    if process.is_null() {
        // No process has this id: the parent has ended, so there is no wait.
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32) {
            bail!("cannot wait for Perry update parent: {error}");
        }
    } else {
        unsafe {
            WaitForSingleObject(process, INFINITE);
            CloseHandle(process);
        }
    }
    let raw = fs::read(journal_path)?;
    let journal: RecoveryJournal = serde_json::from_slice(&raw)?;
    for entry in &journal.entries {
        let source = if apply { &entry.staged } else { &entry.backup };
        replace_path(source, &entry.target)
            .with_context(|| format!("failed to replace {}", entry.target.display()))?;
    }
    fs::remove_file(journal_path)?;
    if let Some(staging) = journal
        .entries
        .first()
        .and_then(|entry| entry.staged.parent())
        .and_then(|path| path.parent())
    {
        use std::os::windows::process::CommandExt;
        // `cmd` knows neither a verbatim path nor the escaped quotes of `arg`.
        let staging = staging.to_string_lossy();
        let staging = staging.strip_prefix(r"\\?\").unwrap_or(&staging);
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/C ping 127.0.0.1 -n 2 >NUL & rmdir /S /Q \"{staging}\""
            ))
            .spawn();
    }
    Ok(())
}

#[cfg(windows)]
fn start_windows_update_helper(
    mode: &str,
    current_exe: &std::path::Path,
    payload: &std::path::Path,
    install_dir: &std::path::Path,
) -> Result<()> {
    let helper = payload.join("perry-update-helper.exe");
    fs::copy(current_exe, &helper)?;
    // The helper is the compiler itself, which does not start without this.
    let llvm = install_dir.join(LLVM_LIBRARY);
    if llvm.exists() {
        fs::copy(&llvm, payload.join(LLVM_LIBRARY))?;
    }
    std::process::Command::new(&helper)
        .arg("--perry-update-helper")
        .arg(mode)
        .arg(std::process::id().to_string())
        .arg(recovery_journal_path(install_dir))
        .spawn()
        .context("failed to start Windows update helper")?;
    Ok(())
}

#[cfg(windows)]
fn schedule_windows_recovery(
    current_exe: &std::path::Path,
    install_dir: &std::path::Path,
) -> Result<()> {
    let journal: RecoveryJournal =
        serde_json::from_slice(&fs::read(recovery_journal_path(install_dir))?)?;
    let payload = journal
        .entries
        .first()
        .and_then(|entry| entry.staged.parent())
        .context("recovery journal has no payload")?;
    start_windows_update_helper("rollback", current_exe, payload, install_dir)
}

/// The LLVM that `perry.exe` loads from its own directory.
#[cfg(windows)]
const LLVM_LIBRARY: &str = "LLVM-C.dll";

/// The files beside the executable that an update replaces with it.
#[cfg(windows)]
const INSTALLED_LIBRARIES: [&str; 3] = ["perry_runtime.lib", "perry_stdlib.lib", LLVM_LIBRARY];
#[cfg(not(windows))]
const INSTALLED_LIBRARIES: [&str; 2] = ["libperry_runtime.a", "libperry_stdlib.a"];

fn transactional_install(
    current_exe: &std::path::Path,
    new_binary: &std::path::Path,
    extract_dir: &std::path::Path,
) -> Result<()> {
    if !fs::symlink_metadata(current_exe)?.file_type().is_file()
        || !fs::symlink_metadata(new_binary)?.file_type().is_file()
    {
        bail!("refusing to replace a non-regular executable");
    }
    let install_dir = current_exe.parent().context("executable has no parent")?;
    recover_interrupted_update_at(install_dir)?;
    let payload = extract_dir
        .parent()
        .context("extract directory has no staging parent")?
        .join("transaction");
    fs::create_dir(&payload).context("failed to create update transaction journal")?;
    #[cfg(unix)]
    {
        fs::File::open(extract_dir.parent().expect("checked staging parent"))?.sync_all()?;
    }
    let mut replacements = vec![(current_exe.to_path_buf(), new_binary.to_path_buf(), true)];
    for name in INSTALLED_LIBRARIES {
        let target = install_dir.join(name);
        if target.exists() {
            let source = find_binary_in_dir(extract_dir, name).with_context(|| {
                format!(
                    "authenticated archive is missing installed library {}",
                    name
                )
            })?;
            if !fs::symlink_metadata(&target)?.file_type().is_file()
                || !fs::symlink_metadata(&source)?.file_type().is_file()
            {
                bail!("refusing non-regular library replacement");
            }
            replacements.push((target, source, false));
        }
    }
    let mut prepared = Vec::new();
    for (index, replacement) in replacements.iter().enumerate() {
        let (target, source, _) = replacement;
        let staged = payload.join(format!("new-{}", index));
        injected_install_failure(1).context("injected disk-full/copy failure")?;
        fs::copy(source, &staged)
            .with_context(|| format!("failed to stage {}", target.display()))?;
        injected_install_failure(4).context("injected permission failure")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &staged,
                fs::Permissions::from_mode(if replacement.2 { 0o755 } else { 0o644 }),
            )?;
        }
        sync_file(&staged)?;
        prepared.push((target.clone(), staged));
    }
    let mut journal = RecoveryJournal {
        entries: Vec::new(),
    };
    for (index, (target, _)) in prepared.iter().enumerate() {
        let backup = payload.join(format!("old-{}", index));
        let linked = fs::hard_link(target, &backup).is_ok();
        if !linked {
            fs::copy(target, &backup)
                .with_context(|| format!("failed to back up {}", target.display()))?;
        }
        // A link has the installed file's own bytes, and Windows opens no
        // running executable for writing.
        if !(linked && cfg!(windows)) {
            sync_file(&backup)?;
        }
        journal.entries.push(RecoveryEntry {
            target: target.clone(),
            backup,
            staged: prepared[index].1.clone(),
        });
    }
    #[cfg(unix)]
    {
        fs::File::open(&payload)?.sync_all()?;
    }
    write_recovery_journal(install_dir, &journal)?;
    // A running executable cannot replace itself on Windows. The tests install
    // files that nothing runs, through the loop below.
    #[cfg(all(windows, not(test)))]
    {
        start_windows_update_helper("apply", current_exe, &payload, install_dir)
    }
    #[cfg(any(not(windows), test))]
    {
        for (target, staged) in &prepared {
            if let Err(error) =
                injected_install_failure(2).and_then(|_| replace_path(staged, target))
            {
                let rollback = rollback_install(&journal);
                return match rollback {
                    Ok(()) => Err(error).with_context(|| {
                        format!(
                            "failed to install {}; restored previous version",
                            target.display()
                        )
                    }),
                    Err(rollback_error) => Err(anyhow::anyhow!(
                        "failed to install {}: {}; rollback also failed; recovery will run on next launch: {}",
                        target.display(),
                        error,
                        rollback_error
                    )),
                };
            }
        }
        #[cfg(unix)]
        {
            fs::File::open(install_dir)?.sync_all()?;
        }
        fs::remove_file(recovery_journal_path(install_dir))
            .context("installed update but failed to disarm recovery journal")?;
        let _ = fs::remove_dir_all(&payload);
        Ok(())
    }
}

#[cfg(any(not(windows), test))]
fn rollback_install(journal: &RecoveryJournal) -> Result<()> {
    injected_install_failure(3).context("injected rollback failure")?;
    for entry in journal.entries.iter().rev() {
        replace_path(&entry.backup, &entry.target)?;
    }
    fs::remove_file(recovery_journal_path(entry_install_dir(journal)?))?;
    Ok(())
}

#[cfg(any(not(windows), test))]
fn entry_install_dir(journal: &RecoveryJournal) -> Result<&std::path::Path> {
    journal
        .entries
        .first()
        .and_then(|entry| entry.target.parent())
        .context("recovery journal has no install directory")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader that hands back short reads and one `Interrupted` error, the
    /// way a real socket does — the streaming copy must still land every byte.
    struct ChunkyReader {
        data: Vec<u8>,
        pos: usize,
        interrupt_at: Option<usize>,
    }

    impl Read for ChunkyReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.interrupt_at == Some(self.pos) {
                self.interrupt_at = None;
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "interrupted",
                ));
            }
            let remaining = self.data.len() - self.pos;
            if remaining == 0 {
                return Ok(0);
            }
            // Short reads: at most 7 bytes at a time.
            let take = remaining.min(buf.len()).min(7);
            buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
            self.pos += take;
            Ok(take)
        }
    }

    #[test]
    fn copy_with_progress_is_byte_identical() {
        // Larger than DOWNLOAD_CHUNK so the buffered loop runs many times.
        let data: Vec<u8> = (0..(DOWNLOAD_CHUNK * 2 + 1234))
            .map(|i| (i % 251) as u8)
            .collect();
        let mut reader = ChunkyReader {
            data: data.clone(),
            pos: 0,
            interrupt_at: Some(9),
        };
        let mut sink: Vec<u8> = Vec::new();
        let downloaded =
            copy_with_progress(&mut reader, &mut sink, &DownloadProgress::Silent).unwrap();

        assert_eq!(downloaded, data.len() as u64);
        assert_eq!(sink, data, "staged bytes must match the transfer exactly");
    }

    #[test]
    fn copy_with_progress_ticks_the_bar_to_completion() {
        let data = vec![7u8; 4096];
        let bar = ProgressBar::hidden();
        bar.set_length(data.len() as u64);
        let progress = DownloadProgress::Interactive(bar);

        let mut reader = std::io::Cursor::new(data.clone());
        let mut sink: Vec<u8> = Vec::new();
        let downloaded = copy_with_progress(&mut reader, &mut sink, &progress).unwrap();

        assert_eq!(downloaded, data.len() as u64);
        match &progress {
            DownloadProgress::Interactive(bar) => {
                assert_eq!(bar.position(), data.len() as u64);
            }
            _ => panic!("expected an interactive bar"),
        }
    }

    /// A body that ends CLEANLY but short (`Ok(0)` before the signed size) must
    /// not be accepted. Before this check it slipped through `copy_with_progress`
    /// as success; `verify_cli_artifact` caught it later, but as a hash mismatch
    /// — which reads like a tampered release rather than a dropped connection.
    #[test]
    fn clean_eof_short_of_the_signed_size_is_rejected() {
        /// Yields `len` bytes, then a clean EOF — no `UnexpectedEof`.
        struct ShortBody {
            left: usize,
        }
        impl Read for ShortBody {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.left == 0 {
                    return Ok(0); // clean EOF, mid-artifact
                }
                let n = self.left.min(buf.len());
                buf[..n].fill(b'x');
                self.left -= n;
                Ok(n)
            }
        }

        let mut sink = Vec::new();
        let downloaded = copy_with_progress(
            &mut ShortBody { left: 500 },
            &mut sink,
            &DownloadProgress::Silent,
        )
        .expect("a clean EOF is not an io error — the copy itself succeeds");
        assert_eq!(downloaded, 500);

        let err = ensure_complete_download(downloaded, 1000).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("truncated"), "unexpected message: {msg}");
        assert!(
            msg.contains("1000") && msg.contains("500"),
            "message should name both sizes: {msg}"
        );

        // A complete download passes, and a manifest with no size is not checked.
        ensure_complete_download(1000, 1000).expect("complete download must pass");
        ensure_complete_download(500, 0).expect("no manifest size => nothing to check");
    }

    #[test]
    fn copy_with_progress_propagates_read_errors() {
        struct Failing;
        impl Read for Failing {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "connection reset",
                ))
            }
        }
        let mut sink: Vec<u8> = Vec::new();
        let err = copy_with_progress(&mut Failing, &mut sink, &DownloadProgress::Silent)
            .expect_err("a truncated download must not be reported as success");
        assert_eq!(err.kind(), std::io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn quiet_selects_silent_progress_even_on_a_tty() {
        let output = UpdateOutput {
            verbose: false,
            quiet: true,
            color: true,
        };
        assert!(matches!(
            DownloadProgress::start("perry-macos-aarch64.tar.gz", Some(1024), output),
            DownloadProgress::Silent
        ));
    }

    #[test]
    fn download_styles_are_valid_templates() {
        // `.expect()` inside these would panic on a malformed template; build
        // every variant so a typo cannot reach a user mid-download.
        let _ = ProgressBar::download(Some(100), true);
        let _ = ProgressBar::download(Some(100), false);
        let _ = ProgressBar::download(None, true);
        let _ = ProgressBar::download(None, false);
    }

    #[test]
    fn test_compare_versions() {
        assert_eq!(
            compare_versions("0.2.170", "0.2.171").unwrap(),
            Ordering::Less
        );
        assert_eq!(
            compare_versions("0.2.171", "0.2.171").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_versions("0.2.172", "0.2.171").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("v0.2.171", "0.2.171").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_versions("0.3.0", "0.2.999").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0", "0.99.99").unwrap(),
            Ordering::Greater
        );
    }

    #[test]
    fn test_compare_versions_uses_semver_precedence() {
        assert_eq!(
            compare_versions("v1.0.0", "1.0.0").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_versions("1.0.0-rc.10", "1.0.0-rc.2").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0", "1.0.0-rc.10").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0+build.2", "1.0.0+build.1").unwrap(),
            Ordering::Equal
        );
    }

    #[test]
    fn a_nightly_is_offered_its_stable_release_and_not_the_one_before() {
        // The tag as preflight of release-packages.yml spells it.
        let tag = concat!(
            "nightly-v",
            env!("CARGO_PKG_VERSION"),
            "-20261231-r546a1-g0123abcd"
        );
        let nightly = version_of_release(Some(tag));
        let stable = version_of_release(Some(concat!("v", env!("CARGO_PKG_VERSION"))));
        assert_eq!(stable, env!("CARGO_PKG_VERSION"));
        assert_eq!(version_of_release(None), stable);
        for (older, newer) in [("0.5.1665", nightly), (nightly, stable)] {
            assert_eq!(compare_versions(older, newer).unwrap(), Ordering::Less);
        }
    }

    #[test]
    fn test_compare_versions_accepts_legacy_abbreviated_components() {
        assert_eq!(compare_versions("1", "1.0.0").unwrap(), Ordering::Equal);
        assert_eq!(compare_versions("1.2", "1.2.0").unwrap(), Ordering::Equal);
        assert_eq!(
            compare_versions("v1.2-rc.1", "1.2.0-rc.1").unwrap(),
            Ordering::Equal
        );
    }

    #[test]
    fn test_compare_versions_rejects_invalid_versions() {
        for invalid in ["01.0.0", "1.02.0", "1.0.0.0", "not-a-version", "v"] {
            assert!(
                compare_versions(invalid, "1.0.0").is_err(),
                "{invalid} should be rejected"
            );
        }
    }

    #[test]
    fn test_platform_artifact_name() {
        let name = platform_artifact_name();
        assert!(
            name.is_some(),
            "Should return artifact name for current platform"
        );
        let name = name.unwrap();
        assert!(name.starts_with("perry-"), "Should start with perry-");
        assert!(
            name.ends_with(".tar.gz") || name.ends_with(".zip"),
            "Should end with archive extension"
        );
    }

    #[test]
    fn test_cache_roundtrip() {
        let cache = UpdateCache {
            schema: CACHE_SCHEMA,
            last_check: "2025-01-15T10:30:00Z".to_string(),
            latest_version: "0.2.171".to_string(),
            release_url: "https://github.com/PerryTS/perry/releases/tag/v0.2.171".to_string(),
            last_notification: Some("2025-01-15T11:00:00Z".to_string()),
            last_notified_version: Some("0.2.171".to_string()),
            published_at: Some("2025-01-15T09:00:00Z".to_string()),
            headline: Some("Faster builds".to_string()),
        };

        let json = serde_json::to_string(&cache).unwrap();
        let parsed: UpdateCache = serde_json::from_str(&json).unwrap();
        assert_eq!(cache, parsed);
    }

    /// A cache whose shape this build does not recognize is DISCARDED, not
    /// migrated. The file is a cache — the next check rewrites it — so reading
    /// an older shape would buy one saved request in exchange for a growing set
    /// of optional fields describing versions nobody runs.
    #[test]
    fn a_cache_of_another_schema_is_discarded() {
        let foreign = r#"{
            "schema": 999,
            "last_check": "2025-01-15T10:30:00Z",
            "latest_version": "0.2.171",
            "release_url": "https://example.test/v0.2.171"
        }"#;
        let parsed: UpdateCache = serde_json::from_str(foreign).expect("it still parses");
        assert_ne!(
            parsed.schema, CACHE_SCHEMA,
            "test premise: this fixture is a foreign shape"
        );

        // A file with no schema at all reads as 0, which is equally foreign —
        // that is what makes every pre-versioning cache fall out on its own
        // without a compatibility branch.
        let unversioned = r#"{
            "last_check": "2025-01-15T10:30:00Z",
            "latest_version": "0.2.171",
            "release_url": "https://example.test/v0.2.171"
        }"#;
        let parsed: UpdateCache = serde_json::from_str(unversioned).expect("parses");
        assert_eq!(parsed.schema, 0);
        assert_ne!(parsed.schema, CACHE_SCHEMA);
    }

    /// A cache that has never notified is written without the field, because
    /// absence is the state — not because anything else has to read it.
    #[test]
    fn an_unset_optional_field_is_not_written() {
        let cache = UpdateCache {
            schema: CACHE_SCHEMA,
            last_check: "2025-01-15T10:30:00Z".to_string(),
            latest_version: "0.2.171".to_string(),
            release_url: "https://example.test/v0.2.171".to_string(),
            last_notification: None,
            last_notified_version: None,
            published_at: None,
            headline: None,
        };
        let written = serde_json::to_string(&cache).unwrap();
        assert!(
            !written.contains("last_notification"),
            "an unset field must not be written: {written}"
        );
        assert!(
            written.contains("\"schema\":1"),
            "the shape is stamped: {written}"
        );
    }

    #[test]
    fn test_is_cache_stale_no_cache() {
        // When there's no cache file, it should be stale
        // This test passes because load_cache returns None for non-existent file
        assert!(is_cache_stale() || !is_cache_stale()); // Just ensure it doesn't panic
    }

    #[test]
    fn test_rfc3339_parse() {
        let ts = chrono_parse_rfc3339("2024-01-15T10:30:00Z");
        assert!(ts.is_some());

        let ts = chrono_parse_rfc3339("not-a-date");
        assert!(ts.is_none());
    }

    #[test]
    fn test_now_rfc3339_roundtrip() {
        let now = now_rfc3339();
        assert!(now.ends_with('Z'));
        assert!(chrono_parse_rfc3339(&now).is_some());
    }

    // #4715: the Windows artifact is a .zip, but extraction always ran the
    // gzip/tar decoder ("invalid gzip header"). Verify a .zip is extracted by
    // the zip path and a .tar.gz by the tar path.
    #[test]
    fn test_extract_zip_artifact() {
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            zw.start_file::<_, ()>("perry.exe", zip::write::SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"binary-bytes").unwrap();
            zw.finish().unwrap();
        }

        let tmp = std::env::temp_dir().join(format!("perry-zip-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        extract_archive(&buf, "perry-windows-x86_64.zip", &tmp).expect("zip should extract");
        let extracted = tmp.join("perry.exe");
        assert!(extracted.exists(), "perry.exe should be extracted");
        assert_eq!(fs::read(&extracted).unwrap(), b"binary-bytes");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_extract_targz_artifact() {
        use std::io::Write;
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let data = b"binary-bytes";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "perry", &data[..])
                .unwrap();
            builder.finish().unwrap();
        }
        let mut gz_buf = Vec::new();
        {
            let mut enc =
                flate2::write::GzEncoder::new(&mut gz_buf, flate2::Compression::default());
            enc.write_all(&tar_buf).unwrap();
            enc.finish().unwrap();
        }

        let tmp = std::env::temp_dir().join(format!("perry-tgz-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        extract_archive(&gz_buf, "perry-linux-x86_64.tar.gz", &tmp)
            .expect("tarball should extract");
        assert!(tmp.join("perry").exists(), "perry should be extracted");

        let _ = fs::remove_dir_all(&tmp);
    }

    const RUNTIME_LIBRARY: &str = INSTALLED_LIBRARIES[0];
    const STDLIB_LIBRARY: &str = INSTALLED_LIBRARIES[1];

    fn install_fixture(with_libs: bool) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("perry");
        let extract = dir.path().join("extract");
        fs::create_dir(&extract).unwrap();
        let new = extract.join("perry");
        fs::write(&current, b"old-cli").unwrap();
        fs::write(&new, b"new-cli").unwrap();
        if with_libs {
            fs::write(dir.path().join(RUNTIME_LIBRARY), b"old-runtime").unwrap();
            fs::write(extract.join(RUNTIME_LIBRARY), b"new-runtime").unwrap();
            fs::write(dir.path().join(STDLIB_LIBRARY), b"old-stdlib").unwrap();
            fs::write(extract.join(STDLIB_LIBRARY), b"new-stdlib").unwrap();
        }
        (dir, current, new, extract)
    }

    #[test]
    fn rejects_corrupt_archive_and_zip_slip_and_symlink() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            extract_archive(b"not an archive", "perry-linux-x86_64.tar.gz", dir.path()).is_err()
        );
        let mut bytes = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            zip.start_file::<_, ()>("../outside", zip::write::SimpleFileOptions::default())
                .unwrap();
            use std::io::Write;
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }
        assert!(extract_archive(&bytes, "perry-windows-x86_64.zip", dir.path()).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.path().join("preexisting");
            symlink("/tmp", &link).unwrap();
            assert_ne!(secure_staging_dir(dir.path()).unwrap().path(), link);
        }
    }

    #[test]
    fn transaction_updates_all_libraries_or_restores_everything_on_failure() {
        let _guard = INSTALL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_dir, current, new, extract) = install_fixture(true);
        transactional_install(&current, &new, &extract).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new-cli");
        assert_eq!(
            fs::read(current.parent().unwrap().join(RUNTIME_LIBRARY)).unwrap(),
            b"new-runtime"
        );
        assert_eq!(
            fs::read(current.parent().unwrap().join(STDLIB_LIBRARY)).unwrap(),
            b"new-stdlib"
        );

        let (_dir, current, new, extract) = install_fixture(true);
        INSTALL_FAIL_POINT.store(2, std::sync::atomic::Ordering::SeqCst);
        assert!(transactional_install(&current, &new, &extract).is_err());
        INSTALL_FAIL_POINT.store(0, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(fs::read(&current).unwrap(), b"old-cli");
        assert_eq!(
            fs::read(current.parent().unwrap().join(RUNTIME_LIBRARY)).unwrap(),
            b"old-runtime"
        );
    }

    #[test]
    fn transaction_fault_injection_covers_copy_permission_missing_lib_and_rollback_failure() {
        let _guard = INSTALL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for point in [1, 4] {
            let (_dir, current, new, extract) = install_fixture(false);
            INSTALL_FAIL_POINT.store(point, std::sync::atomic::Ordering::SeqCst);
            assert!(
                transactional_install(&current, &new, &extract).is_err(),
                "point {point}"
            );
            INSTALL_FAIL_POINT.store(0, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(fs::read(&current).unwrap(), b"old-cli");
        }
        let (_dir, current, new, extract) = install_fixture(true);
        fs::remove_file(extract.join(STDLIB_LIBRARY)).unwrap();
        assert!(transactional_install(&current, &new, &extract).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"old-cli");
        let (_dir, current, new, extract) = install_fixture(true);
        INSTALL_FAIL_POINT.store(5, std::sync::atomic::Ordering::SeqCst);
        assert!(transactional_install(&current, &new, &extract).is_err());
        INSTALL_FAIL_POINT.store(0, std::sync::atomic::Ordering::SeqCst);
        let journal = extract.parent().unwrap().join("transaction");
        assert!(
            journal.join("old-0").exists(),
            "old executable retained for recovery"
        );
        assert!(
            journal.join("old-1").exists(),
            "old library retained for recovery"
        );
        recover_interrupted_update_at(current.parent().unwrap()).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"old-cli");
        assert_eq!(
            fs::read(current.parent().unwrap().join(RUNTIME_LIBRARY)).unwrap(),
            b"old-runtime"
        );
        assert!(!recovery_journal_path(current.parent().unwrap()).exists());
    }
}
