//! The Node.js release a Perry program presents itself as.
//!
//! One declaration for every place the Node version is observable:
//! `process.version`, `process.versions` (`node`, `v8`, `uv`, `modules`,
//! `napi`), the `process.report` header, `navigator.userAgent`,
//! `napi_get_node_version` / `napi_get_version`, and the JS backend's
//! fallback. Realm declarations name these constants with the value form
//! `release(NAME)` (see `perry-runtime-manifest`), so the compiler's realm
//! facts and the runtime values cannot disagree.
//!
//! Perry links no V8 or libuv; `V8_VERSION` and `UV_VERSION` are the versions
//! that Node release ships, reported for consumers that parse them.

/// Node's `semver` for the release, as `process.versions.node` reports it.
macro_rules! node_semver {
    () => {
        "24.22.1"
    };
}

/// `process.versions.node`.
pub const NODE_SEMVER: &str = node_semver!();
/// `process.version`.
pub const NODE_VERSION: &str = concat!("v", node_semver!());
/// The release's components, as `napi_get_node_version` reports them.
pub const NODE_MAJOR: u32 = 24;
pub const NODE_MINOR: u32 = 22;
pub const NODE_PATCH: u32 = 1;
/// `napi_node_version.release` and `process.release.name`.
pub const NODE_RELEASE_NAME: &str = "node";
/// `process.versions.v8`: the V8 line Node 24 ships.
pub const V8_VERSION: &str = "13.6.233.17";
/// `process.versions.uv`: the libuv Node 24 ships.
pub const UV_VERSION: &str = "1.51.0";
/// `process.versions.modules`: Node 24's `NODE_MODULE_VERSION` (addon ABI).
pub const NODE_MODULE_VERSION: &str = "137";
/// Highest Node-API version the host implements: what `napi_get_version`
/// and `process.versions.napi` report (Node 24 and 26 both report 10).
pub const NAPI_VERSION: u32 = 10;
/// `process.versions.napi`.
pub const NAPI_VERSION_STRING: &str = "10";

/// `process.versions.perry`: the workspace version, which this crate shares.
pub const PERRY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The string constant a realm declaration names with `release(NAME)`.
pub fn constant(name: &str) -> Option<&'static str> {
    Some(match name {
        "NODE_VERSION" => NODE_VERSION,
        "PERRY_VERSION" => PERRY_VERSION,
        "NODE_SEMVER" => NODE_SEMVER,
        "NODE_RELEASE_NAME" => NODE_RELEASE_NAME,
        "V8_VERSION" => V8_VERSION,
        "UV_VERSION" => UV_VERSION,
        "NODE_MODULE_VERSION" => NODE_MODULE_VERSION,
        "NAPI_VERSION_STRING" => NAPI_VERSION_STRING,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn the_release_is_one_node_24_version() {
        assert_eq!(NODE_MAJOR, 24);
        assert_eq!(
            NODE_SEMVER,
            format!("{NODE_MAJOR}.{NODE_MINOR}.{NODE_PATCH}")
        );
        assert_eq!(NODE_VERSION, format!("v{NODE_SEMVER}"));
        assert_eq!(NAPI_VERSION_STRING, format!("{NAPI_VERSION}"));
        assert!(V8_VERSION.starts_with("13.6."), "Node 24 ships V8 13.6");
        for name in [
            "NODE_VERSION",
            "PERRY_VERSION",
            "NODE_SEMVER",
            "NODE_RELEASE_NAME",
            "V8_VERSION",
            "UV_VERSION",
            "NODE_MODULE_VERSION",
            "NAPI_VERSION_STRING",
        ] {
            assert!(constant(name).is_some(), "{name}");
        }
        assert_eq!(constant("NODE_MAJOR"), None);
    }
}
