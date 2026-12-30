//! Compiler/runtime archive compatibility stamping (#8752).
//!
//! A stale `libperry_runtime` used to pass discovery and fail much later with
//! undefined symbols. The runtime embeds a small version/build record; this
//! module streams the archive to find it and rejects a version skew before
//! linking.
//!
//! Only the version is compared. The compiler does not link perry-runtime, so
//! it has no runtime build id of its own to compare: the object cache keys on
//! a hash of the perry binary, and a runtime linked into it would make every
//! runtime edit miss every cached object. What codegen takes from the runtime
//! is the GC effects table, read from the archive's `.gc-effects` sidecar,
//! which is checked against the archive bytes on every compile and whose
//! digest is in every object key (`gc_effects_sidecar`). An archive built from
//! other runtime sources of the same version links; a table that disagrees
//! with it is refused there.

use anyhow::{Result, bail};
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const STAMP_MAGIC: &str = "PERRY_RUNTIME_BUILD_STAMP_V1";
const STAMP_PREFIX: &[u8] = b"PERRY_RUNTIME_BUILD_STAMP_V1|";
const MAX_STAMP_LEN: usize = 512;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RuntimeBuildStamp {
    version: String,
    build_id: String,
}

/// The runtime version this compiler links: its own.
const EXPECTED_VERSION: &str = env!("CARGO_PKG_VERSION");

impl RuntimeBuildStamp {
    fn parse(bytes: &[u8]) -> std::result::Result<Self, String> {
        let text =
            std::str::from_utf8(bytes).map_err(|error| format!("stamp is not UTF-8: {error}"))?;
        let mut fields = text.split('|');
        if fields.next() != Some(STAMP_MAGIC) {
            return Err("unexpected stamp format".to_string());
        }
        let version = fields
            .next()
            .and_then(|field| field.strip_prefix("version="))
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "stamp has no version".to_string())?;
        let build_id = fields
            .next()
            .and_then(|field| field.strip_prefix("build="))
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "stamp has no build id".to_string())?;
        if fields.next().is_some() {
            return Err("stamp has unexpected fields".to_string());
        }
        Ok(Self {
            version: version.to_string(),
            build_id: build_id.to_string(),
        })
    }

    fn short_build_id(&self) -> String {
        let (kind, value) = self
            .build_id
            .split_once(':')
            .unwrap_or(("build", self.build_id.as_str()));
        let short: String = value.chars().take(12).collect();
        match kind {
            "git" => format!("commit {short}"),
            "src" => format!("source {short}"),
            _ => format!("build {short}"),
        }
    }
}

impl fmt::Display for RuntimeBuildStamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{} ({})", self.version, self.short_build_id())
    }
}

#[derive(Debug)]
pub(crate) enum RuntimeLibraryStatus {
    Compatible(RuntimeBuildStamp),
    MissingStamp,
    MalformedStamp(String),
    Mismatch { found: RuntimeBuildStamp },
    Unreadable(io::Error),
}

enum ScannedStamp {
    Missing,
    Bytes(Vec<u8>),
    Unterminated,
}

/// Stream instead of reading the whole archive into memory. Release runtime
/// archives can be tens of megabytes, while the record is at most 512 bytes.
/// `memmem` keeps the scan fast in `perry-dev`, where this crate is built at
/// opt-level 1 and a byte loop costs a noticeable share of every compile.
fn scan_stamp(path: &Path) -> io::Result<ScannedStamp> {
    let finder = memchr::memmem::Finder::new(STAMP_PREFIX);
    let keep = STAMP_PREFIX.len() - 1;
    let mut file = File::open(path)?;
    let mut chunk = vec![0_u8; 64 * 1024];
    let mut window = Vec::with_capacity(chunk.len() + keep);
    let mut record: Option<Vec<u8>> = None;

    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(match record {
                Some(_) => ScannedStamp::Unterminated,
                None => ScannedStamp::Missing,
            });
        }
        if let Some(bytes) = record.as_mut() {
            if let Some(done) = extend_record(bytes, &chunk[..read]) {
                return Ok(done);
            }
            continue;
        }
        window.extend_from_slice(&chunk[..read]);
        if let Some(at) = finder.find(&window) {
            let mut bytes = Vec::new();
            if let Some(done) = extend_record(&mut bytes, &window[at..]) {
                return Ok(done);
            }
            record = Some(bytes);
        } else {
            // Keep a prefix-length tail so a marker split across reads is found.
            window.drain(..window.len().saturating_sub(keep));
        }
    }
}

/// Appends `data` up to the record's NUL terminator; `None` means read more.
fn extend_record(bytes: &mut Vec<u8>, data: &[u8]) -> Option<ScannedStamp> {
    let end = memchr::memchr(0, data);
    let take = end.unwrap_or(data.len());
    if bytes.len() + take > MAX_STAMP_LEN {
        return Some(ScannedStamp::Unterminated);
    }
    bytes.extend_from_slice(&data[..take]);
    end.map(|_| ScannedStamp::Bytes(std::mem::take(bytes)))
}

pub(crate) fn runtime_library_status(path: &Path) -> RuntimeLibraryStatus {
    // Only a stamp is kept: the other outcomes are the way to an error.
    let scanned = super::kept_digests::kept(path, "build stamp", || match scan_stamp(path) {
        Ok(ScannedStamp::Bytes(bytes)) => {
            String::from_utf8(bytes).map_err(|error| Ok(ScannedStamp::Bytes(error.into_bytes())))
        }
        other => Err(other),
    })
    .map(|text| ScannedStamp::Bytes(text.into_bytes()))
    .or_else(|other| other);
    let found = match scanned {
        Ok(ScannedStamp::Missing) => return RuntimeLibraryStatus::MissingStamp,
        Ok(ScannedStamp::Unterminated) => {
            return RuntimeLibraryStatus::MalformedStamp(
                "embedded stamp is unterminated or too long".to_string(),
            );
        }
        Ok(ScannedStamp::Bytes(bytes)) => match RuntimeBuildStamp::parse(&bytes) {
            Ok(stamp) => stamp,
            Err(error) => return RuntimeLibraryStatus::MalformedStamp(error),
        },
        Err(error) => return RuntimeLibraryStatus::Unreadable(error),
    };
    if found.version == EXPECTED_VERSION {
        RuntimeLibraryStatus::Compatible(found)
    } else {
        RuntimeLibraryStatus::Mismatch { found }
    }
}

pub(crate) fn runtime_library_diagnostic(path: &Path, status: &RuntimeLibraryStatus) -> String {
    let expected = format!("v{EXPECTED_VERSION}");
    let reason = match status {
        RuntimeLibraryStatus::Compatible(found) => {
            return format!("{} ({found}, matches this Perry)", path.display());
        }
        RuntimeLibraryStatus::MissingStamp => format!(
            "library build: unknown ({} has no build stamp and predates compatibility checks)\n  Perry build: {expected}",
            path.display()
        ),
        RuntimeLibraryStatus::MalformedStamp(error) => format!(
            "library build: unknown (invalid stamp in {}: {error})\n  Perry build: {expected}",
            path.display()
        ),
        RuntimeLibraryStatus::Mismatch { found } => format!(
            "library build: {found}\n  Perry build: {expected}\n  library: {}",
            path.display()
        ),
        RuntimeLibraryStatus::Unreadable(error) => format!(
            "could not inspect {}: {error}\n  Perry build: {expected}",
            path.display()
        ),
    };

    format!(
        "runtime library does not match this Perry compiler:\n  {reason}\n\
         The archive may be stale. Rebuild the compiler and both archives together with \
         `cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static` \
         and replace {} with the matching runtime archive, or reinstall Perry \
         so the binary and libraries come from the same package.",
        path.display()
    )
}

pub(crate) fn ensure_runtime_library_compatible(path: &Path) -> Result<()> {
    let status = runtime_library_status(path);
    if matches!(&status, RuntimeLibraryStatus::Compatible(_)) {
        return Ok(());
    }
    bail!(runtime_library_diagnostic(path, &status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_archive(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().expect("create archive fixture");
        file.write_all(bytes).expect("write archive fixture");
        file
    }

    fn current() -> RuntimeBuildStamp {
        RuntimeBuildStamp {
            version: EXPECTED_VERSION.to_string(),
            build_id: "src:0123456789abcdef".to_string(),
        }
    }

    fn encoded(stamp: &RuntimeBuildStamp) -> Vec<u8> {
        format!(
            "noise{STAMP_MAGIC}|version={}|build={}\0trailer",
            stamp.version, stamp.build_id
        )
        .into_bytes()
    }

    #[test]
    fn accepts_matching_embedded_stamp() {
        let expected = current();
        let archive = write_archive(&encoded(&expected));
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::Compatible(found) if found == expected
        ));
    }

    #[test]
    fn finds_stamp_across_reader_chunk_boundary() {
        let expected = current();
        let mut bytes = vec![b'x'; 64 * 1024 - 7];
        bytes.extend(encoded(&expected));
        let archive = write_archive(&bytes);
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::Compatible(_)
        ));
    }

    #[test]
    fn reads_stamp_body_across_reader_chunk_boundary() {
        let expected = current();
        let mut bytes = vec![b'x'; 64 * 1024 - STAMP_PREFIX.len() - 5];
        bytes.extend(encoded(&expected));
        let archive = write_archive(&bytes);
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::Compatible(found) if found == expected
        ));
    }

    #[test]
    fn rejects_stamp_longer_than_the_record_limit() {
        let mut bytes = STAMP_PREFIX.to_vec();
        bytes.extend(vec![b'v'; MAX_STAMP_LEN]);
        bytes.push(0);
        let archive = write_archive(&bytes);
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::MalformedStamp(_)
        ));
    }

    #[test]
    fn rejects_unstamped_legacy_archive_with_refresh_help() {
        let archive = write_archive(b"!<arch>\nlegacy runtime contents");
        let status = runtime_library_status(archive.path());
        assert!(matches!(&status, RuntimeLibraryStatus::MissingStamp));
        let diagnostic = runtime_library_diagnostic(archive.path(), &status);
        assert!(diagnostic.contains("has no build stamp"));
        assert!(diagnostic.contains("perry-runtime-static"));
        assert!(diagnostic.contains(&archive.path().display().to_string()));
    }

    #[test]
    fn rejects_mismatched_archive_and_names_both_builds() {
        let expected = current();
        let stale = RuntimeBuildStamp {
            version: "0.0.1".to_string(),
            build_id: "git:1111111111111111111111111111111111111111".to_string(),
        };
        let archive = write_archive(&encoded(&stale));
        let status = runtime_library_status(archive.path());
        assert!(matches!(&status, RuntimeLibraryStatus::Mismatch { .. }));
        let diagnostic = runtime_library_diagnostic(archive.path(), &status);
        assert!(diagnostic.contains(&stale.to_string()));
        assert!(diagnostic.contains(&format!("Perry build: v{}", expected.version)));
        assert!(diagnostic.contains("archive may be stale"));
        assert!(diagnostic.contains("-p perry -p perry-runtime-static -p perry-stdlib-static"));
    }

    /// The archive's build id is not compared: an archive of the same version
    /// built from other runtime sources links (its GC effects sidecar speaks
    /// for its bytes).
    #[test]
    fn accepts_same_version_from_other_runtime_sources() {
        let other = RuntimeBuildStamp {
            version: EXPECTED_VERSION.to_string(),
            build_id: "src:fedcba9876543210".to_string(),
        };
        let archive = write_archive(&encoded(&other));
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::Compatible(found) if found == other
        ));
    }

    #[test]
    fn rejects_unterminated_stamp() {
        let archive =
            write_archive(format!("{STAMP_MAGIC}|version=1.0.0|build=git:abc").as_bytes());
        assert!(matches!(
            runtime_library_status(archive.path()),
            RuntimeLibraryStatus::MalformedStamp(_)
        ));
    }
}
