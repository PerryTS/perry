//! #501 — host-controlled per-package capability enforcement.
//!
//! The "big lever" of the supply-chain hardening series. Most npm
//! packages will never declare capabilities themselves; control sits
//! entirely in the host application's `package.json`. This module
//! walks each lowered HIR module, derives the capability tokens its
//! stdlib calls would need (`fs:read`, `crypto`, …), and reports
//! violations against the per-package policy supplied by the driver.
//!
//! What a module calls comes from its source ([`crate::stdlib_reach`]);
//! [`permissions_of`] says which token each function needs.
//!
//! `*` in a policy means "every capability allowed" — the escape
//! hatch for `host` code that the policy lookup should never gate.
//!
//! ## What's deferred (documented for follow-up)
//!
//! - Per-host `net:<host>` tokens — requires the URL-literal extraction
//!   pass (#502 is the matching feature). The token taxonomy is
//!   forward-compatible: a policy entry `net:api.example.com` would
//!   match URLs whose extracted host equals `api.example.com` once
//!   the URL-extraction landed.
//! - `time` — Date.now / performance.now. Side-channel paranoia.
//! - Capability inheritance through user-defined wrappers ("if `lodash`
//!   calls a host helper that calls `fs.readFile`, who's accountable?").
//!   Current attribution is by the file containing the call site
//!   (correct for the common case where deps live under
//!   `node_modules/<pkg>/`).

use crate::ir::{Expr, Module, package_name_for_source_path};
use crate::stdlib_reach::{self, StdlibUse, WHOLE};
use crate::walker::module_for_each_expr;
use std::collections::{BTreeMap, BTreeSet};

/// One refused stdlib call site under the capability policy. The
/// driver assembles these across every module and surfaces them as a
/// single combined diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityViolation {
    /// Source file the call appears in.
    pub source: String,
    /// Owning npm package name (`@scope/pkg` or `lodash`) if the
    /// source path lives under `node_modules/<pkg>/...`; `None` for
    /// host source.
    pub package: Option<String>,
    /// Capability token required for the call (e.g. `"fs:read"`).
    pub required: &'static str,
    /// Short kind label for the diagnostic (e.g. `"fs.readFileSync"`).
    pub kind: String,
}

/// Map a (resolved) package name to its allowed capability set. The
/// special key `"*"` is the default that applies to any package not
/// explicitly listed. The host's own code (`None` package) is always
/// granted `*` unconditionally — gating host code is what the
/// `--lockdown` mode (#496) is for.
pub type CapabilityPolicy = BTreeMap<String, Vec<String>>;

/// Walk a single HIR module collecting capability violations against
/// `policy`: a second look at what [`audit_capabilities_of_uses`] judges. `host_package` is the host application's package name
/// (read from its own `package.json` `name`), used to attribute
/// violations to the host bucket (always granted `*`).
pub fn audit_module_capabilities(
    hir_module: &Module,
    source: &str,
    policy: &CapabilityPolicy,
    host_package: Option<&str>,
) -> Vec<CapabilityViolation> {
    let Some((package, allowed)) = checked_package(source, policy, host_package) else {
        return Vec::new();
    };
    let mut violations = Vec::new();
    module_for_each_expr(hir_module, &mut |expr| {
        if let Some((cap, kind)) =
            required_capability(expr).filter(|(cap, _)| !allows(allowed, cap))
        {
            let v = CapabilityViolation {
                source: source.to_string(),
                package: Some(package.clone()),
                required: cap,
                kind: kind.to_string(),
            };
            if !violations.contains(&v) {
                violations.push(v);
            }
        }
    });
    violations
}

fn allows(allowed: &[String], permission: &str) -> bool {
    allowed.iter().any(|name| name == permission)
}

/// The package that `source` belongs to and what it may do, or `None` where
/// nothing is checked: the host's own code, and a package that may do all.
fn checked_package<'p>(
    source: &str,
    policy: &'p CapabilityPolicy,
    host_package: Option<&str>,
) -> Option<(String, &'p [String])> {
    let package = package_name_for_source_path(source)?;
    if host_package == Some(package.as_str()) {
        return None;
    }
    let allowed = policy.get(&package).or_else(|| policy.get("*"));
    let allowed = allowed.map(Vec::as_slice).unwrap_or_default();
    (!allows(allowed, "*")).then_some((package, allowed))
}

/// Does `policy` limit what the source at `source` may do?
pub fn is_limited(source: &str, policy: &CapabilityPolicy, host_package: Option<&str>) -> bool {
    checked_package(source, policy, host_package).is_some()
}

/// Do `uses` need no permission at all?
pub(crate) fn needs_none(uses: &BTreeSet<StdlibUse>) -> bool {
    uses.iter()
        .all(|used| permissions_of(&used.module, &used.member).is_empty())
}

/// The violations among `uses`, what the source at `source` takes from the
/// runtime.
pub fn audit_capabilities_of_uses(
    uses: &BTreeSet<StdlibUse>,
    source: &str,
    policy: &CapabilityPolicy,
    host_package: Option<&str>,
) -> Vec<CapabilityViolation> {
    let Some((package, allowed)) = checked_package(source, policy, host_package) else {
        return Vec::new();
    };
    let mut violations = Vec::new();
    for used in uses {
        for &required in permissions_of(&used.module, &used.member) {
            let violation = CapabilityViolation {
                source: source.to_string(),
                package: Some(package.clone()),
                required,
                kind: used.label(),
            };
            if !allows(allowed, required) && !violations.contains(&violation) {
                violations.push(violation);
            }
        }
    }
    violations
}

const NONE: &[&str] = &[];
const ALL: &[&str] = &["*"];
const FS: &[&str] = &["fs:read", "fs:write"];
const FS_READ: &[&str] = &["fs:read"];
const FS_WRITE: &[&str] = &["fs:write"];
const EXEC: &[&str] = &["proc:exec"];
const CONNECT: &[&str] = &["net:connect"];
const LISTEN: &[&str] = &["net:listen"];
const NET: &[&str] = &["net:connect", "net:listen"];

/// What a package needs to use `member` of `module`. A module or member that
/// has no line here needs everything it could do.
fn permissions_of(module: &str, member: &str) -> &'static [&'static str] {
    let is_constant = !member.is_empty()
        && member != WHOLE
        && member
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    match module {
        stdlib_reach::GLOBAL => match member {
            "fetch" => &["net:fetch"],
            "WebSocket" | "EventSource" | "WebTransport" | "XMLHttpRequest" => CONNECT,
            WHOLE => ALL,
            _ => NONE,
        },
        "fs" | "fs/promises" => fs_permissions(member),
        "child_process" | "cluster" | "node-pty" | "bun-pty" | "@lydell/node-pty" => EXEC,
        "crypto" | "bcrypt" | "argon2" => &["crypto"],
        "http" | "https" | "http2" => match member {
            "createServer" | "createSecureServer" | "Server" | "performServerHandshake" => LISTEN,
            "get"
            | "request"
            | "connect"
            | "ClientRequest"
            | "Agent"
            | "globalAgent"
            | "WebSocket"
            | "setGlobalProxyFromEnv" => CONNECT,
            "IncomingMessage"
            | "OutgoingMessage"
            | "ServerResponse"
            | "Http2ServerRequest"
            | "Http2ServerResponse"
            | "validateHeaderName"
            | "validateHeaderValue"
            | "isValidHeaderName"
            | "isValidHeaderValue"
            | "maxHeaderSize"
            | "constants"
            | "getDefaultSettings"
            | "getPackedSettings"
            | "getUnpackedSettings"
            | "sensitiveHeaders"
            | "CloseEvent"
            | "MessageEvent"
            | "setMaxIdleHTTPParsers" => NONE,
            _ if is_constant => NONE,
            _ => NET,
        },
        "net" | "tls" => match member {
            "createServer" | "Server" | "BoundSocket" => LISTEN,
            "connect" | "createConnection" | "Socket" | "Stream" | "TLSSocket" => CONNECT,
            "isIP"
            | "isIPv4"
            | "isIPv6"
            | "BlockList"
            | "SocketAddress"
            | "getDefaultAutoSelectFamily"
            | "setDefaultAutoSelectFamily"
            | "getDefaultAutoSelectFamilyAttemptTimeout"
            | "setDefaultAutoSelectFamilyAttemptTimeout"
            | "getCiphers"
            | "rootCertificates"
            | "getCACertificates"
            | "convertALPNProtocols"
            | "checkServerIdentity"
            | "createSecureContext"
            | "SecureContext" => NONE,
            _ if is_constant => NONE,
            _ => NET,
        },
        "dgram" => NET,
        "dns" | "dns/promises" => match member {
            "getServers" | "getDefaultResultOrder" | "setDefaultResultOrder" => NONE,
            _ if is_constant => NONE,
            _ => CONNECT,
        },
        "sqlite" | "better-sqlite3" | "bun:sqlite" | "sharp" => FS,
        "process" => match member {
            "env" => &["proc:env"],
            "argv" | "argv0" | "execArgv" => &["proc:argv"],
            "kill" | "_kill" => EXEC,
            "loadEnvFile" => &["fs:read", "proc:env"],
            "report" => &["fs:write", "proc:env"],
            "binding" | "_linkedBinding" | "dlopen" | "execve" | "_eval" | "_debugProcess" => ALL,
            WHOLE => &["proc:env", "proc:argv", "proc:exec"],
            _ => NONE,
        },
        "v8" => match member {
            "writeHeapSnapshot"
            | "setHeapSnapshotNearHeapLimit"
            | "setHeapProfileNearHeapLimit"
            | "takeCoverage"
            | WHOLE => FS_WRITE,
            _ => NONE,
        },
        "trace_events" => FS_WRITE,
        "test" => match member {
            "run" => EXEC,
            _ => NONE,
        },
        "module" => match member {
            "builtinModules"
            | "isBuiltin"
            | "createRequire"
            | "SourceMap"
            | "findSourceMap"
            | "constants"
            | "stripTypeScriptTypes"
            | "syncBuiltinESMExports" => NONE,
            "findPackageJSON" => FS_READ,
            _ => ALL,
        },
        "bun" => match member {
            "spawn" | "spawnSync" | "$" | "Terminal" => EXEC,
            "serve" | "listen" => LISTEN,
            "connect" | "udpSocket" | "redis" | "RedisClient" | "s3" | "S3Client" | "dns" => {
                CONNECT
            }
            "fetch" => &["net:fetch"],
            "file" | "write" => FS,
            "Glob" | "which" | "resolveSync" | "resolve" => FS_READ,
            "env" => &["proc:env"],
            "argv" => &["proc:argv"],
            "password" | "CryptoHasher" => &["crypto"],
            "version"
            | "revision"
            | "semver"
            | "sleep"
            | "sleepSync"
            | "deepEquals"
            | "hash"
            | "inspect"
            | "nanoseconds"
            | "escapeHTML"
            | "stringWidth"
            | "stripANSI"
            | "wrapAnsi"
            | "color"
            | "peek"
            | "gc"
            | "fileURLToPath"
            | "pathToFileURL"
            | "TOML"
            | "YAML"
            | "JSONL"
            | "stdin"
            | "stdout"
            | "stderr"
            | "main"
            | "Transpiler"
            | "gzipSync"
            | "gunzipSync"
            | "deflateSync"
            | "inflateSync"
            | "zstdCompress"
            | "zstdCompressSync"
            | "zstdDecompress"
            | "zstdDecompressSync"
            | "randomUUIDv7"
            | "isStandaloneExecutable"
            | "isMainThread" => NONE,
            _ => ALL,
        },
        "assert"
        | "assert/strict"
        | "async_hooks"
        | "buffer"
        | "console"
        | "constants"
        | "diagnostics_channel"
        | "domain"
        | "events"
        | "os"
        | "path"
        | "path/posix"
        | "path/win32"
        | "perf_hooks"
        | "punycode"
        | "querystring"
        | "readline"
        | "readline/promises"
        | "sea"
        | "stream"
        | "stream/consumers"
        | "stream/promises"
        | "stream/web"
        | "streams"
        | "string_decoder"
        | "sys"
        | "test/reporters"
        | "timers"
        | "timers/promises"
        | "tty"
        | "url"
        | "util"
        | "util/types"
        | "worker_threads"
        | "zlib"
        | "perry/gc"
        | "perry/i18n"
        | "perry/thread"
        | "perry/yoga" => NONE,
        _ if module.starts_with("@parcel/watcher") => FS_READ,
        _ => ALL,
    }
}

fn fs_permissions(member: &str) -> &'static [&'static str] {
    let name = member.strip_suffix("Sync").unwrap_or(member);
    match name {
        "access" | "exists" | "readFile" | "readdir" | "readlink" | "realpath" | "stat"
        | "statfs" | "lstat" | "fstat" | "read" | "readv" | "opendir" | "glob" | "watch"
        | "watchFile" | "unwatchFile" | "createReadStream" | "openAsBlob" | "ReadStream"
        | "FileReadStream" => FS_READ,
        "appendFile" | "chmod" | "chown" | "createWriteStream" | "fchmod" | "fchown"
        | "fdatasync" | "fsync" | "ftruncate" | "futimes" | "lchmod" | "lchown" | "lutimes"
        | "mkdir" | "mkdtemp" | "mkdtempDisposable" | "rm" | "rmdir" | "truncate" | "unlink"
        | "utimes" | "write" | "writeFile" | "writev" | "WriteStream" | "FileWriteStream"
        | "Utf8Stream" => FS_WRITE,
        "close" | "constants" | "Dirent" | "Dir" | "Stats" | "F_OK" | "R_OK" | "W_OK" | "X_OK" => {
            NONE
        }
        // `open`, `copyFile`, `cp`, `rename`, `link` and `symlink` give a file a
        // second name or both kinds of access.
        _ => FS,
    }
}

/// Map a single HIR expression to the `(capability_token, kind)`
/// pair it requires, or `None` if the expression doesn't touch a
/// gated stdlib surface. Specialised HIR variants land first; the
/// general-shape `NativeMethodCall` fallback covers anything routed
/// through a stdlib namespace without a dedicated variant.
fn required_capability(expr: &Expr) -> Option<(&'static str, &'static str)> {
    Some(match expr {
        // fs:read
        Expr::FsReadFileSync(_) => ("fs:read", "fs.readFileSync"),
        Expr::FsReadFileBinary(_) => ("fs:read", "fs.readFile"),
        Expr::FsExistsSync(_) => ("fs:read", "fs.existsSync"),

        // fs:write
        Expr::FsWriteFileSync(_, _) => ("fs:write", "fs.writeFileSync"),
        Expr::FsAppendFileSync(_, _) => ("fs:write", "fs.appendFileSync"),
        Expr::FsMkdirSync(_) => ("fs:write", "fs.mkdirSync"),
        Expr::FsUnlinkSync(_) => ("fs:write", "fs.unlinkSync"),
        Expr::FsRmRecursive(_) => ("fs:write", "fs.rmRecursive"),

        // proc:env / proc:argv
        Expr::ProcessEnv | Expr::EnvGet(_) => ("proc:env", "process.env"),
        Expr::ProcessArgv => ("proc:argv", "process.argv"),

        // proc:exec
        Expr::ChildProcessExec { .. } => ("proc:exec", "child_process.exec"),
        Expr::ChildProcessExecSync { .. } => ("proc:exec", "child_process.execSync"),
        Expr::ChildProcessSpawn { .. } => ("proc:exec", "child_process.spawn"),
        Expr::ChildProcessFork { .. } => ("proc:exec", "child_process.fork"),
        Expr::ChildProcessSpawnSync { .. } => ("proc:exec", "child_process.spawnSync"),
        Expr::ChildProcessSpawnBackground { .. } => ("proc:exec", "child_process.spawnBackground"),
        Expr::ChildProcessGetProcessStatus(_) => ("proc:exec", "child_process.getProcessStatus"),
        Expr::ChildProcessKillProcess(_) => ("proc:exec", "child_process.killProcess"),

        // net:fetch
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. }
            if callee.is_global_fetch_callee() =>
        {
            ("net:fetch", "fetch")
        }
        Expr::FetchGetWithAuth { .. } => ("net:fetch", "fetch (with auth)"),
        Expr::FetchPostWithAuth { .. } => ("net:fetch", "fetch POST (with auth)"),

        // net:listen / net:connect
        Expr::NetCreateServer { .. } => ("net:listen", "net.createServer"),
        Expr::NetCreateConnection { .. } => ("net:connect", "net.createConnection"),
        Expr::NetConnect { .. } => ("net:connect", "net.connect"),

        // General-shape NativeMethodCall fallback for namespaces
        // without dedicated variants (or method names we haven't
        // hard-coded above).
        Expr::NativeMethodCall { module, .. } => match module.as_str() {
            "child_process" => ("proc:exec", "child_process.<call>"),
            "crypto" => ("crypto", "crypto.<call>"),
            _ => return None,
        },

        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Stmt;

    fn empty_module() -> Module {
        Module::new("test")
    }

    fn pol(entries: &[(&str, &[&str])]) -> CapabilityPolicy {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn host_code_unconditionally_allowed() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        // Empty policy — would normally block.
        let v = audit_module_capabilities(&m, "/repo/src/main.ts", &pol(&[]), Some("hostapp"));
        assert!(v.is_empty());
    }

    #[test]
    fn host_named_package_is_host() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/hostapp/lib/x.ts",
            &pol(&[]),
            Some("hostapp"),
        );
        // Even though the path is in node_modules, the package name
        // matches the host's, so it gets the host's free pass.
        assert!(v.is_empty());
    }

    #[test]
    fn unlisted_dep_inherits_star_default() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        // `*` default allows everything.
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/somedep/lib.ts",
            &pol(&[("*", &["*"])]),
            Some("hostapp"),
        );
        assert!(v.is_empty());
    }

    #[test]
    fn explicit_deny_blocks_call() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/lodash/template.js",
            &pol(&[("lodash", &[])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].required, "fs:read");
        assert_eq!(v[0].kind, "fs.readFileSync");
        assert_eq!(v[0].package.as_deref(), Some("lodash"));
    }

    #[test]
    fn granted_capability_passes() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/axios/lib.ts",
            &pol(&[("axios", &["fs:read", "net:fetch"])]),
            Some("hostapp"),
        );
        assert!(v.is_empty());
    }

    #[test]
    fn star_token_grants_everything() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::FsWriteFileSync(
            Box::new(Expr::String("/x".into())),
            Box::new(Expr::String("body".into())),
        )));
        m.init.push(Stmt::Expr(Expr::ChildProcessExecSync {
            command: Box::new(Expr::String("ls".into())),
            options: None,
        }));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/anywhere/lib.ts",
            &pol(&[("anywhere", &["*"])]),
            Some("hostapp"),
        );
        assert!(v.is_empty());
    }

    #[test]
    fn dep_specific_overrides_star_default() {
        // `*` grants `["crypto"]`, but `lodash` is explicitly empty.
        // The dep-specific entry wins.
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/lodash/template.js",
            &pol(&[("lodash", &[]), ("*", &["crypto", "fs:read"])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].required, "fs:read");
    }

    #[test]
    fn scoped_package_name_extracted() {
        let mut m = empty_module();
        m.init
            .push(Stmt::Expr(Expr::FsReadFileSync(Box::new(Expr::String(
                "/x".into(),
            )))));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/@scope/pkg/lib.ts",
            &pol(&[("@scope/pkg", &[])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].package.as_deref(), Some("@scope/pkg"));
    }

    #[test]
    fn child_process_requires_proc_exec() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::ChildProcessExecSync {
            command: Box::new(Expr::String("ls".into())),
            options: None,
        }));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/lodash/lib.ts",
            &pol(&[("lodash", &["fs:read"])]), // fs but no proc:exec
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].required, "proc:exec");
    }

    #[test]
    fn process_env_requires_proc_env() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::ProcessEnv));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/dotenv/lib.ts",
            &pol(&[("dotenv", &[])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].required, "proc:env");
    }

    #[test]
    fn fetch_requires_net_fetch() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::GlobalGet(0)),
                property: "fetch".into(),
            }),
            args: vec![Expr::String("https://x.com/y".into()), Expr::Object(vec![])],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        }));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/axios/lib.ts",
            &pol(&[("axios", &["fs:read"])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].required, "net:fetch");
    }

    #[test]
    fn general_native_call_through_crypto() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: 0,
            module: "crypto".into(),
            class_name: None,
            object: None,
            method: "randomBytes".into(),
            args: vec![],
        }));
        let v = audit_module_capabilities(
            &m,
            "/repo/node_modules/lodash/lib.ts",
            &pol(&[("lodash", &[])]),
            Some("hostapp"),
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].required, "crypto");
    }

    #[test]
    fn call_inside_closure_is_checked() {
        use crate::lower::expr_function::closure_type_params_tests::lower_src;
        let m = lower_src(
            "import { execSync } from 'child_process';\nsetTimeout(() => execSync('ls'));",
        );
        let mut policy = CapabilityPolicy::new();
        policy.insert("*".into(), vec![]);
        let v = audit_module_capabilities(&m, "/repo/node_modules/pkg/index.js", &policy, None);
        assert!(v.iter().any(|v| v.required == "proc:exec"), "{v:?}");
    }
}
