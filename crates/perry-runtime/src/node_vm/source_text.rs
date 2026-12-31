//! `node:vm` source-text helpers: the cached-data hash/bytes format and the
//! parts a module text has.
//!
//! Split out of `node_vm.rs` to keep that file under the 2,000-line cap
//! (#10750); pure relocation.

use super::CACHE_PREFIX;

pub(super) fn source_hash(kind: u8, source: &str, params: &[String]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in [kind]
        .iter()
        .copied()
        .chain(source.as_bytes().iter().copied())
    {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for param in params {
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        for byte in param.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

pub(super) fn cached_data_bytes(kind: u8, hash: u64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(CACHE_PREFIX.len() + 9);
    bytes.extend_from_slice(CACHE_PREFIX);
    bytes.push(kind);
    bytes.extend_from_slice(&hash.to_le_bytes());
    bytes
}

pub(super) fn cache_bytes_accepted(bytes: &[u8], kind: u8, hash: u64) -> bool {
    bytes == cached_data_bytes(kind, hash).as_slice()
}

pub(super) fn extract_source_map_url(source: &str) -> Option<String> {
    for line in source.lines().rev() {
        let trimmed = line.trim();
        let marker = if let Some(idx) = trimmed.find("sourceMappingURL=") {
            idx + "sourceMappingURL=".len()
        } else {
            continue;
        };
        let tail = trimmed[marker..].trim();
        let tail = tail.strip_suffix("*/").unwrap_or(tail).trim();
        if !tail.is_empty() {
            return Some(tail.to_string());
        }
    }
    None
}

/// The parts of a module text (`dyn_eval::module::parse`).
#[derive(Default)]
pub(crate) struct ModuleText {
    /// The text without its imports and exports.
    pub script: String,
    pub requests: Vec<Request>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    /// The requests of `export * from`.
    pub stars: Vec<usize>,
    pub has_top_level_await: bool,
}

pub(crate) type Attributes = Vec<(String, String)>;

#[derive(PartialEq)]
pub(crate) struct Request {
    pub specifier: String,
    pub attributes: Attributes,
}

/// What a module takes from another one.
pub(crate) enum What {
    Name(String),
    Namespace,
}

pub(crate) struct Import {
    pub request: usize,
    pub what: What,
    pub local: String,
}

pub(crate) struct Export {
    pub name: String,
    pub origin: Origin,
}

pub(crate) enum Origin {
    Local(String),
    Request(usize, What),
}
