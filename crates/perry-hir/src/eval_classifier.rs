//! #1678 (Phase 0 of #1677) — classify `new Function` / `Function(...)` /
//! `eval(...)` call sites and emit a precise refusal diagnostic.
//!
//! Perry is an ahead-of-time compiler: it never executes a code string at
//! runtime. Before this module, the `Function`/`eval` shapes silently fell
//! through to a broken lowering — a bare `Function`/`eval` ident lowers to
//! the `GlobalGet(0)` sentinel (→ runtime `TypeError: value is not a
//! function`) and `new Function(...)` to an unknown-class `Expr::New`
//! (→ a class_id=0 empty-object placeholder). Neither named *why* the call
//! couldn't compile, and there was no single decision point every later
//! phase of #1677 could build on.
//!
//! This module is that decision point. It buckets each call site into:
//!
//! 1. [`EvalBucket::ConstFoldable`] — the body argument is a compile-time
//!    constant string (string literal / substitution-free template, or no
//!    body at all). Phase 1 (#1679) will compile these to native functions.
//! 2. [`EvalBucket::KnownLibraryCodegen`] — the call originates from a
//!    recognized code-generating library (`fast-json-stringify`, `ajv`,
//!    `find-my-way`). Phases 2–4 (#1680/#1681/#1682) move these to build
//!    time.
//! 3. [`EvalBucket::RuntimeUnknown`] — none of the above; a genuinely
//!    runtime-dynamic code string. This is the only bucket Phase 0 refuses.
//!
//! Phase 0 is pure analysis + reporting: it does **not** compile, fold, or
//! evaluate anything. Buckets 1 and 2 keep their existing (placeholder)
//! lowering so the future phases that own them can swap it out without a
//! behaviour change here; only bucket 3 turns into a hard compile error.
//!
//! `PERRY_EVAL_DIAG=1` logs every classified site (package + `file:line` +
//! bucket) to stderr, so a single compile reveals which dependencies hit
//! each bucket.
//!
//! ## #5206 — deferred-runtime-error default vs. strict refusal
//!
//! As of #5206 the runtime-unknown bucket no longer blocks the build by
//! default. Two compile modes select what happens to a bucket-3 site:
//!
//! - **defer** (the default, non-strict): the site is compiled to a value
//!   that throws a descriptive [`Error`] *only when it is actually
//!   invoked* (an `eval(...)` call throws when evaluated; a `new
//!   Function(...)` returns a function that throws when called). Each such
//!   site is recorded in a thread-local sink so the compile driver can
//!   print a single visible end-of-build notice listing the degraded
//!   sites (count + kind + `file:line`).
//! - **error** (strict, opt-in): restores the historical hard compile-time
//!   refusal — every bucket-3 site fails the build with [`EvalClassification::refusal_message`].
//!
//! The mode is a thread-local set at compile entry from the CLI flag
//! (`--strict-eval`) and project config (`perry.eval` / `perry.strict`).
//! `PERRY_ALLOW_EVAL=1` is kept for back-compat: it forces non-strict
//! (defer) mode and so overrides a strict config/flag for a one-off build,
//! mirroring `#503`'s `PERRY_ALLOW_DYNAMIC_STDLIB`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use swc_ecma_ast as ast;

/// Native renderer code must reach the realm capability/CSP boundary.
pub fn native_aot_only() -> bool {
    crate::NATIVE_FRONTEND_HOST
}

/// Which arbitrary-code-execution surface a classified site is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalSurface {
    /// `eval(code)`.
    Eval,
    /// `Function(params..., body)` called without `new`.
    FunctionCall,
    /// `new Function(params..., body)`.
    NewFunction,
}

impl EvalSurface {
    /// Human-readable call shape for diagnostics.
    pub fn label(self) -> &'static str {
        match self {
            EvalSurface::Eval => "eval(...)",
            EvalSurface::FunctionCall => "Function(...)",
            EvalSurface::NewFunction => "new Function(...)",
        }
    }
}

/// The classification bucket — see the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalBucket {
    /// Body is a compile-time-constant string (or absent). → #1679.
    ConstFoldable,
    /// Originates from a recognized codegen library. → #1680/#1681/#1682.
    KnownLibraryCodegen,
    /// Genuinely runtime-dynamic. Refused by Phase 0.
    RuntimeUnknown,
}

impl EvalBucket {
    /// Short tag used in `--diag` log lines.
    pub fn tag(self) -> &'static str {
        match self {
            EvalBucket::ConstFoldable => "const-foldable",
            EvalBucket::KnownLibraryCodegen => "known-library-codegen",
            EvalBucket::RuntimeUnknown => "runtime-unknown",
        }
    }
}

/// npm packages whose `new Function`/`Function(...)`/`eval(...)` calls are
/// recognized as build-time-knowable code generation (the Fastify JIT
/// trio, see #1677). A call from one of these lands in
/// [`EvalBucket::KnownLibraryCodegen`] even when its body is a runtime
/// value, because the *input* to the codegen (a schema, a route table) is
/// build-time-knowable — later phases evaluate them at build time.
pub const KNOWN_CODEGEN_PACKAGES: &[&str] = &["fast-json-stringify", "ajv", "find-my-way"];

/// A classified `eval`/`Function` call site plus its provenance. Pure data
/// — the lowering site decides whether to refuse based on [`Self::bucket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalClassification {
    /// Which surface (`eval` / `Function` / `new Function`).
    pub surface: EvalSurface,
    /// Which bucket the body argument put this site in.
    pub bucket: EvalBucket,
    /// Originating npm package name, or `None` for user/host source.
    pub package: Option<String>,
    /// Source file the call appears in.
    pub file: String,
    /// 1-based line of the call, or 0 when the source line is unknown.
    pub line: usize,
    /// For const-foldable sites, a short preview of the body string (used
    /// only in `--diag` output). `None` for the other buckets.
    pub body_preview: Option<String>,
}

impl EvalClassification {
    /// Phase 0 refuses exactly the runtime-unknown bucket.
    pub fn is_refused(&self) -> bool {
        self.bucket == EvalBucket::RuntimeUnknown
    }

    /// `file:line` (line omitted when unknown). Built from the call's byte
    /// offset against the currently-installed module source.
    pub fn location(&self) -> String {
        if self.line == 0 {
            self.file.clone()
        } else {
            format!("{}:{}", self.file, self.line)
        }
    }

    /// `(in package `pkg`)` / `(user source)` provenance label.
    pub fn provenance(&self) -> String {
        match &self.package {
            Some(pkg) => format!("in package `{}`", pkg),
            None => "user source".to_string(),
        }
    }

    /// The bucket-3 refusal message: names the surface, `file:line`, the
    /// originating package, and the available remedies. Includes the
    /// location inline so it surfaces regardless of which command renders
    /// the error (the span is also attached by `lower_bail!` for `perry
    /// check`'s snippet emitter).
    pub fn refusal_message(&self) -> String {
        format!(
            "`{surface}` is refused at compile time: {loc} ({prov}). Perry is an \
             ahead-of-time compiler — it cannot evaluate a code string built from \
             runtime data. (#1677)\n\
             \n\
             Options:\n\
             - Replace the generated function with an ordinary function or closure.\n\
             - If the body is a build-time constant string, a future release will \
               compile it natively (#1679).\n\
             - If this comes from a code-generating library, only \
               `fast-json-stringify`, `ajv`, and `find-my-way` are recognized so far \
               (#1680/#1681/#1682) — file an issue against #1677 naming the package.\n\
             - This refusal is strict-eval mode. The default (`perry.eval = \"defer\"`) \
               instead compiles the site to a runtime error that throws only if reached, \
               and prints a compile-time notice. Drop `--strict-eval` / `perry.eval = \
               \"error\"` (or set `PERRY_ALLOW_EVAL=1`) to use it.",
            surface = self.surface.label(),
            loc = self.location(),
            prov = self.provenance(),
        )
    }

    /// The descriptive message a *deferred* bucket-3 site throws at runtime
    /// when it is actually reached (#5206). Names the surface and the
    /// `file:line` so a crash points straight back at the offending source.
    pub fn deferred_runtime_error_message(&self) -> String {
        let what = match self.surface {
            EvalSurface::Eval => "eval()",
            EvalSurface::FunctionCall | EvalSurface::NewFunction => "new Function()",
        };
        format!(
            "{what} cannot run in an ahead-of-time compiled binary ({loc})",
            loc = self.location(),
        )
    }

    /// One `--diag` log line: surface, `file:line`, provenance, bucket, and
    /// (for const-foldable sites) a body preview.
    pub fn diag_line(&self) -> String {
        let preview = match &self.body_preview {
            Some(b) => format!(" body={:?}", b),
            None => String::new(),
        };
        format!(
            "[perry-eval-diag] {surface} @ {loc} ({prov}) -> {bucket}{preview}",
            surface = self.surface.label(),
            loc = self.location(),
            prov = self.provenance(),
            bucket = self.bucket.tag(),
        )
    }
}

/// Peel parens and return the constant string value of `expr` if it is a
/// string literal or a substitution-free template literal. `None` for any
/// other shape (a variable, concatenation, call result, …).
///
/// Public so Phase 1 (#1679) const-folding decides constness the *same*
/// way the Phase 0 classifier does — the fold must agree with the bucket.
pub fn const_string_of(expr: &ast::Expr) -> Option<String> {
    let mut e = expr;
    while let ast::Expr::Paren(p) = e {
        e = p.expr.as_ref();
    }
    match e {
        ast::Expr::Lit(ast::Lit::Str(s)) => Some(s.value.as_str().unwrap_or("").to_string()),
        ast::Expr::Tpl(tpl) if tpl.exprs.is_empty() => {
            // A template with no `${}` substitutions is a constant. Prefer
            // the cooked value (escapes resolved, WTF-8 → may be `None` for
            // a lone surrogate); fall back to the raw text.
            tpl.quasis.first().map(|q| {
                q.cooked
                    .as_ref()
                    .and_then(|c| c.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| q.raw.as_str().to_string())
            })
        }
        // Constant string concatenation: `'a' + 'b' + 'c'`. Test262's
        // procedurally-generated eval cases split a body across `+`-joined
        // string literals (one segment per `switch` case / `if` branch), so
        // the whole argument is still a constant the AOT eval fold can run.
        // Only fold when BOTH operands are themselves constant strings — a
        // numeric `+` (or a string + non-constant) is not a constant body.
        ast::Expr::Bin(bin) if bin.op == ast::BinaryOp::Add => {
            let mut left = const_string_of(&bin.left)?;
            let right = const_string_of(&bin.right)?;
            left.push_str(&right);
            Some(left)
        }
        _ => None,
    }
}

/// Truncate a body preview so `--diag` lines stay readable.
fn preview(body: &str) -> String {
    const MAX: usize = 48;
    if body.chars().count() > MAX {
        let head: String = body.chars().take(MAX).collect();
        format!("{}…", head)
    } else {
        body.to_string()
    }
}

/// Classify a single `eval`/`Function`/`new Function` call site. Pure
/// analysis — `body_arg` is the code-string argument (the *last* arg for
/// `Function`, the *only* arg for `eval`; `None` when the call has no
/// body argument). `byte_offset` is the call's `span.lo.0`, resolved to a
/// line against the currently-installed module source.
pub fn classify(
    surface: EvalSurface,
    body_arg: Option<&ast::Expr>,
    source_file_path: &str,
    byte_offset: u32,
) -> EvalClassification {
    let package = crate::ir::package_name_for_source_path(source_file_path).map(|s| s.to_string());

    // Bucket 1: const-foldable. A missing body argument is an empty
    // (hence constant) function body, so it folds too.
    let const_body = match body_arg {
        Some(arg) => const_string_of(arg),
        None => Some(String::new()),
    };

    let (bucket, body_preview) = if let Some(body) = &const_body {
        (EvalBucket::ConstFoldable, Some(preview(body)))
    } else if package
        .as_deref()
        .is_some_and(|p| KNOWN_CODEGEN_PACKAGES.contains(&p))
    {
        // Bucket 2: recognized codegen library with a runtime-built body.
        (EvalBucket::KnownLibraryCodegen, None)
    } else {
        // Bucket 3: genuinely runtime-dynamic.
        (EvalBucket::RuntimeUnknown, None)
    };

    EvalClassification {
        surface,
        bucket,
        package,
        file: source_file_path.to_string(),
        line: crate::ir::current_module_line_at(byte_offset).unwrap_or(0),
        body_preview,
    }
}

/// Whether `PERRY_EVAL_DIAG` is set to a truthy value — enables per-site
/// classification logging.
pub fn eval_diag_enabled() -> bool {
    env_flag("PERRY_EVAL_DIAG")
}

/// Whether `PERRY_ALLOW_EVAL` is set — forces non-strict (defer) mode for a
/// one-off build, overriding any strict flag/config (back-compat with the
/// pre-#5206 escape hatch).
pub fn eval_override_enabled() -> bool {
    env_flag("PERRY_ALLOW_EVAL")
}

/// Whether to present runtime dynamic-code generation as *unavailable* to
/// capability probes. A trivial no-op `new Function("")` / `Function("")` is the
/// canonical dynamic-codegen feature-test (`try { new Function(""), true } catch
/// { false }` — the same shape a CSP `unsafe-eval` policy blocks). When this is
/// on, that probe throws at *construction* instead of const-folding to a no-op
/// function, so feature-detecting libraries (e.g. zod 4's object-validator JIT)
/// take their non-codegen interpreter fallback, which perry compiles normally.
///
/// **Default ON.** Perry is ahead-of-time compiled and can NEVER honor a runtime
/// `new Function(<string built at runtime>)` — such a call throws at
/// construction (`js_function_ctor_from_strings`). Folding the empty-body probe
/// to a working no-op makes the capability probe *lie*: a JIT then enables its
/// codegen path and throws on the first real dynamic body (uncaught, this rejects
/// the surrounding async work). Reporting the capability honestly as unavailable
/// is both more correct for an AOT binary and lets such libraries run. Opt out —
/// restoring the spec-literal empty-function fold (Node returns an empty
/// function) — with `PERRY_EVAL_CSP=0` (also `off`/`false`/`no`). Only the
/// trivial no-op probe is affected: real literal bodies (`new Function("return
/// 42")`, the `return this` globalThis polyfill) still fold, so those idioms are
/// unaffected.
pub fn eval_csp_probe_unavailable() -> bool {
    match std::env::var("PERRY_EVAL_CSP") {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        ),
        Err(_) => true,
    }
}

/// Whether `PERRY_ALLOW_UNIMPLEMENTED` is set — forces non-strict (defer) mode
/// for recognized-but-unimplemented node/stdlib APIs (#5245), overriding any
/// strict flag/config for a one-off build. This is the back-compat alias of the
/// pre-#5245 `#463` escape hatch: it used to skip the gate entirely (silent
/// fall-through); it now force-defers the site to a throw-on-reach runtime error
/// AND records it in the end-of-compile notice, like the default path.
pub fn unimplemented_override_enabled() -> bool {
    std::env::var_os("PERRY_ALLOW_UNIMPLEMENTED").is_some()
}

thread_local! {
    /// `true` when strict-eval mode is active for the current compile: a
    /// runtime-unknown (`bucket-3`) site is a hard compile-time refusal.
    /// `false` (the default) defers it to a throw-on-reach runtime error.
    /// Set once at compile entry (and re-applied per rayon worker) via
    /// [`set_eval_strict_mode`].
    static EVAL_STRICT_MODE: RefCell<bool> = const { RefCell::new(false) };

    /// `true` when strict-unimplemented mode is active for the current compile
    /// (#5245): a reference to a recognized-but-unimplemented node/stdlib API is
    /// a hard compile-time refusal (the historical `#463` behavior). `false`
    /// (the default) defers it to a throw-on-reach runtime error and records the
    /// site for the end-of-compile notice. Set once at compile entry (and
    /// re-applied per rayon worker) via [`set_unimplemented_strict_mode`].
    static UNIMPL_STRICT_MODE: RefCell<bool> = const { RefCell::new(false) };
}

/// Sites that were deferred to a runtime error during this compile (#5206).
/// Process-global (not thread-local) because modules lower on rayon worker
/// threads while the driver drains this at the end of the build to print the
/// visible "degraded sites" notice. De-duplicated by `(kind, location)` so a
/// module lowered more than once isn't counted twice.
static EVAL_DEFERRED_SITES: Mutex<Vec<DeferredEvalSite>> = Mutex::new(Vec::new());

/// A site that was compiled to a deferred throw-on-reach runtime error
/// instead of failing the build. Reported in the end-of-compile notice.
///
/// #5206 introduced this for runtime-unknown `eval(...)` / `new Function(...)`
/// sites; #5230 generalized it to any ahead-of-time-unsupported surface
/// (currently also a non-resolvable dynamic `import(...)`). The `kind` string
/// distinguishes the surface (`eval(...)`, `new Function(...)`, `import(...)`)
/// so a single notice can list every degraded site of every kind together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredEvalSite {
    /// Display label of the surface, e.g. `new Function(...)` or `import(...)`.
    pub kind: String,
    /// `file:line` of the site.
    pub location: String,
    /// What, specifically, was degraded — for an unimplemented-API site the
    /// dotted symbol (`lodash.omit`). `None` for surfaces where the kind
    /// label already says everything there is to say (`eval(...)`).
    ///
    /// Without this the notice read `unimplemented API   src/app.ts:3`, which
    /// names neither the module nor the member. A user whose build printed
    /// that line had no way to tell which call went missing short of running
    /// the program and reaching the throw — and a caller that swallows the
    /// throw never even gets that.
    pub detail: Option<String>,
    /// A concrete, copy-pasteable fix for this site, when one exists. Today
    /// this is the `perry.compilePackages` escape hatch for a member Perry's
    /// bundled npm shim doesn't implement.
    pub remedy: Option<String>,
}

/// Set strict-eval mode for the current compile thread. `true` restores the
/// historical hard compile-time refusal of runtime-unknown sites; `false`
/// (the default) defers them to throw-on-reach runtime errors. Called once
/// at compile entry. `PERRY_ALLOW_EVAL` always wins (forces `false`).
pub fn set_eval_strict_mode(strict: bool) {
    EVAL_STRICT_MODE.with(|s| *s.borrow_mut() = strict && !eval_override_enabled());
}

/// Whether strict-eval mode is active for the current compile.
pub fn eval_strict_mode() -> bool {
    EVAL_STRICT_MODE.with(|s| *s.borrow())
}

/// Set strict-unimplemented mode for the current compile thread (#5245).
/// `true` restores the historical hard `#463` compile-time refusal of a
/// recognized-but-unimplemented node/stdlib API; `false` (the default) defers
/// it to a throw-on-reach runtime error. Called once at compile entry.
/// `PERRY_ALLOW_UNIMPLEMENTED` always wins (forces `false`).
pub fn set_unimplemented_strict_mode(strict: bool) {
    UNIMPL_STRICT_MODE.with(|s| *s.borrow_mut() = strict && !unimplemented_override_enabled());
}

/// Whether strict-unimplemented mode is active for the current compile.
pub fn unimplemented_strict_mode() -> bool {
    UNIMPL_STRICT_MODE.with(|s| *s.borrow())
}

/// `kind` tag used for unimplemented-API sites in the shared end-of-compile
/// notice (#5245). Kept as a constant so the notice and any tests agree.
pub const UNIMPLEMENTED_API_KIND: &str = "unimplemented API";

/// What a lowering site should do with a recognized-but-unimplemented
/// node/stdlib API reference (#5245). Mirrors [`EvalDecision`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnimplementedDecision {
    /// Strict-unimplemented mode: fail the build with the `#463` refusal.
    Refuse,
    /// Default (defer) mode, the `PERRY_ALLOW_UNIMPLEMENTED` override, or a
    /// tree-shake deferral: compile the reference to a value that throws this
    /// descriptive message only if it is actually reached.
    DeferToRuntimeError(String),
}

/// Resolve a `file:line` location from a source path + byte offset, the same
/// way [`EvalClassification::location`] does (line omitted when unknown). Used
/// by the unimplemented-API gate sites (#5245), which don't build a full
/// [`EvalClassification`].
pub fn location_string(source_file_path: &str, byte_offset: u32) -> String {
    match crate::ir::current_module_line_at(byte_offset) {
        Some(line) if line != 0 => format!("{source_file_path}:{line}"),
        _ => source_file_path.to_string(),
    }
}

/// Build the descriptive message a *deferred* unimplemented-API site throws at
/// runtime when it is actually reached (#5245). `api` is the dotted display
/// label (e.g. `process.binding`); `location` is `file:line`.
///
/// When `api` names a member of a *bundled npm shim* the message also carries
/// the fix, because in that case the missing member is not a Perry-wide
/// limitation the user has to wait on — the real package is one
/// `perry.compilePackages` entry away. See [`shimmed_package_remedy`].
pub fn unimplemented_runtime_error_message(api: &str, location: &str) -> String {
    let base = format!("{api} is not implemented in Perry (ahead-of-time) ({location})");
    match shimmed_package_remedy(api) {
        Some(remedy) => format!("{base}. {remedy}"),
        None => base,
    }
}

/// The npm package name behind a dotted API label, when that label names a
/// member of a package Perry serves from a **bundled native shim**.
///
/// Returns `None` for Node builtins (`fs.cp` — there is no npm source to
/// compile instead), for Perry-owned modules (`perry/gc`), and for anything
/// that isn't in `NATIVE_MODULES`.
///
/// The module is the label minus its last dotted segment, so `lodash.omit` →
/// `lodash` and `decimal.js.foo` → `decimal.js`. A deeper label like
/// `crypto.subtle.digest` yields `crypto.subtle`, which is not a native module
/// name, so it correctly falls through to `None`.
pub fn shimmed_package_module(api: &str) -> Option<&str> {
    let (module, _member) = api.rsplit_once('.')?;
    // The gate sites pass whichever spelling the user imported, so normalize
    // before the builtin check — `is_node_builtin_module` expects a stripped
    // name and `node:fs.bogus` would otherwise sail past it.
    let module = module.strip_prefix("node:").unwrap_or(module);
    if crate::ir::is_node_builtin_module(module) {
        return None;
    }
    // Perry-owned surfaces (`perry`, `perry/thread`, `perry/gc`) have no npm
    // package behind them — pointing at `compilePackages` would be nonsense.
    if module == "perry" || module.starts_with("perry/") {
        return None;
    }
    crate::ir::is_native_module(module).then_some(module)
}

/// The `perry.compilePackages` remedy sentence for an unimplemented member of
/// a bundled npm shim, or `None` when no such remedy applies.
///
/// This is the actionable half of the #463 diagnostic. Perry decides on the
/// user's behalf to serve a natively-shimmed npm package from its own partial
/// implementation instead of the installed source; when that implementation is
/// missing the member the program actually calls, the resulting failure is a
/// consequence of *Perry's* substitution, and the user can undo it. Saying so
/// at the point of failure is the difference between a 30-second fix and an
/// afternoon.
pub fn shimmed_package_remedy(api: &str) -> Option<String> {
    let module = shimmed_package_module(api)?;
    Some(format!(
        "`{module}` is served by Perry's bundled native shim, which implements only part of \
         the package's API. To compile the real npm source instead, add it to \
         `perry.compilePackages` in package.json: {{ \"perry\": {{ \"compilePackages\": \
         [\"{module}\"] }} }}"
    ))
}

/// The single decision point every unimplemented-API gate (#463 sites in
/// `expr_member` / `expr_call`) funnels through (#5245).
///
/// - **strict-unimplemented** mode → [`UnimplementedDecision::Refuse`]: the
///   caller raises the historical `#463` compile-time error.
/// - **default** (defer) mode, the `PERRY_ALLOW_UNIMPLEMENTED` override, or an
///   armed tree-shake deferral sink → records the site for the end-of-compile
///   notice (except the tree-shake path, which records its own deferral) and
///   returns [`UnimplementedDecision::DeferToRuntimeError`] with the message the
///   caller should compile to a throw-on-reach value.
///
/// `refusal_message` is the full `#463` message (used for the strict error and
/// the tree-shake deferral sink). `api` is the dotted API label and `location`
/// is `file:line` — both feed the deferred runtime message and the notice.
/// `byte_offset` is the site's `span.lo.0` (for the tree-shake sink).
pub fn check_unimplemented_api(
    refusal_message: &str,
    api: &str,
    location: &str,
    byte_offset: u32,
) -> UnimplementedDecision {
    // The runtime message is baked into the program, so it names the remapped
    // path; the end-of-compile notice below keeps the real one.
    let runtime_msg =
        unimplemented_runtime_error_message(api, &crate::source_remap::baked_path(location));

    // Tree-shake deferral (mirrors `check_site`): when the sink is armed for a
    // node_modules module lowered under tree-shaking, record the refusal and
    // compile to the throw-on-reach value — the module may be pruned. The
    // driver re-raises a surviving deferral (strict) or surfaces it (defer).
    if crate::deferral::try_defer_refusal(refusal_message.to_string(), byte_offset) {
        return UnimplementedDecision::DeferToRuntimeError(runtime_msg);
    }

    if unimplemented_strict_mode() {
        return UnimplementedDecision::Refuse;
    }

    // Default (defer) mode or the `PERRY_ALLOW_UNIMPLEMENTED` override: record
    // the site for the visible end-of-compile notice and defer. The API name
    // and the shim remedy ride along so the notice can name what broke and
    // how to fix it — pre-#7204 it printed only `unimplemented API <file:line>`.
    record_deferred_unimplemented_api(location, api);
    UnimplementedDecision::DeferToRuntimeError(runtime_msg)
}

/// Record an unimplemented-API site with the detail the notice needs to be
/// actionable: the dotted symbol, and the `perry.compilePackages` remedy when
/// the module is a bundled npm shim.
pub fn record_deferred_unimplemented_api(location: impl Into<String>, api: &str) {
    push_deferred_site(DeferredEvalSite {
        kind: UNIMPLEMENTED_API_KIND.to_string(),
        location: location.into(),
        detail: Some(api.to_string()),
        remedy: shimmed_package_remedy(api),
    });
}

/// Record a deferred ahead-of-time-unsupported site for the end-of-compile
/// notice. Shared sink for every degraded surface (#5206 eval / `new Function`,
/// #5230 dynamic `import(...)`). Idempotent per `(kind, location)` so the same
/// site lowered more than once (rayon re-lower, two passes) isn't double-counted.
///
/// `kind` is the display label of the surface (e.g. `import(...)`); `location`
/// is `file:line`.
pub fn record_deferred_aot_site(kind: impl Into<String>, location: impl Into<String>) {
    push_deferred_site(DeferredEvalSite {
        kind: kind.into(),
        location: location.into(),
        detail: None,
        remedy: None,
    });
}

/// Shared idempotent insert for every `record_deferred_*` entry point.
/// `detail`/`remedy` are a deterministic function of `(kind, location)`, so
/// full-struct equality dedupes exactly as the historical `(kind, location)`
/// comparison did.
fn push_deferred_site(site: DeferredEvalSite) {
    if let Ok(mut v) = EVAL_DEFERRED_SITES.lock() {
        if !v.contains(&site) {
            v.push(site);
        }
    }
}

/// Record a deferred bucket-3 eval/Function site for the end-of-compile notice.
fn record_deferred_site(classification: &EvalClassification) {
    record_deferred_aot_site(
        classification.surface.label().to_string(),
        classification.location(),
    );
}

/// #10421: the program can construct a function from runtime strings through a
/// path no recorded site stands for — a known-codegen-library site, a
/// `Function(...)` whose constant fold failed, or the constructor reached as a
/// value (`const F = Function`, `ctx.Function`, `fn.constructor(...)`). Only
/// ever set to `true` during a compile; process-global for the same reason as
/// [`EVAL_DEFERRED_SITES`], and cleared with it by the notice drain.
static DYNAMIC_FUNCTION_REACHABLE: AtomicBool = AtomicBool::new(false);

/// Record that the program being compiled can reach the runtime `Function`
/// constructor, so the auto-optimized runtime keeps the `dyn-eval`
/// interpreter. Over-reporting costs binary size only; a miss compiles a
/// program that throws at runtime while a `PERRY_NO_AUTO_OPTIMIZE=1` build of
/// it works.
pub fn note_dynamic_function_reachable() {
    DYNAMIC_FUNCTION_REACHABLE.store(true, Ordering::Relaxed);
}

/// Import bindings the pre-scan of the module at the recorded source path
/// left to the driver, which alone knows the other modules:
///
/// - `X.Function` / `X.eval` receivers `X`. Such a read reaches the
///   constructor unless `X` is an imported TypeScript enum: an enum object
///   holds the values of its members and nothing else.
/// - computed keys `k` of `globalThis[k]` / `f[k]` (`f` a function). Such a
///   read may be `f.constructor` unless `k` is bound to another module's
///   exported `const` symbol ([`note_symbol_exports`]): a symbol never equals
///   the string `"constructor"`.
///
/// Until the driver has resolved them ([`resolve_deferred_import_bindings`])
/// they count as a reach ([`has_deferred_dynamic_code_sites`]).
static DEFERRED_IMPORT_BINDINGS: Mutex<Vec<(String, DeferredImports)>> = Mutex::new(Vec::new());

/// What one module's pre-scan deferred ([`DEFERRED_IMPORT_BINDINGS`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DeferredImports {
    /// Local names of the `X.Function` / `X.eval` receivers.
    pub(crate) enum_receivers: Vec<String>,
    /// Local names of the computed keys.
    pub(crate) symbol_keys: Vec<String>,
}

/// `(module path, exported name)` of every exported binding that holds a
/// symbol for the whole run: a module-scope `const` initialized by a direct
/// `Symbol(..)` / `Symbol.for(..)` call that lowers to the symbol intrinsic
/// (`function_ctor_reach::symbol_exports`). An import binding of one is the
/// same symbol (ES import bindings are immutable, and a `const` never changes).
static SYMBOL_EXPORTS: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

/// The pre-scan of the module at `path` found import bindings that reach the
/// constructor unless the driver resolves them, and nothing else that does.
pub(crate) fn defer_import_bindings(path: &str, deferred: DeferredImports) {
    if let Ok(mut v) = DEFERRED_IMPORT_BINDINGS.lock() {
        v.push((path.to_string(), deferred));
    }
}

/// The module at `path` exports the symbol consts `names`.
pub(crate) fn note_symbol_exports(path: &str, names: Vec<String>) {
    if let Ok(mut s) = SYMBOL_EXPORTS.lock() {
        s.extend(names.into_iter().map(|n| (path.to_string(), n)));
    }
}

/// Does the module at `path` export `name` as a symbol const
/// ([`SYMBOL_EXPORTS`])?
pub fn is_symbol_export(path: &str, name: &str) -> bool {
    SYMBOL_EXPORTS
        .lock()
        .is_ok_and(|s| s.contains(&(path.to_string(), name.to_string())))
}

/// The driver resolves the deferred bindings once every module is known:
/// `is_imported_enum(path, local)` holds when `local` in the module at `path`
/// is bound to another module's enum, `is_imported_symbol(path, local)` when
/// it is bound to another module's symbol export ([`is_symbol_export`]). Any
/// other receiver may hold the constructor (`context.Function`), any other
/// key may be `"constructor"`.
pub fn resolve_deferred_import_bindings(
    is_imported_enum: impl Fn(&str, &str) -> bool,
    is_imported_symbol: impl Fn(&str, &str) -> bool,
) {
    let pending = DEFERRED_IMPORT_BINDINGS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    if pending.iter().any(|(path, d)| {
        d.enum_receivers.iter().any(|n| !is_imported_enum(path, n))
            || d.symbol_keys.iter().any(|n| !is_imported_symbol(path, n))
    }) {
        note_dynamic_function_reachable();
    }
}

/// Has a module already reached the constructor (deferred receivers aside)?
pub(crate) fn function_ctor_reach_found() -> bool {
    DYNAMIC_FUNCTION_REACHABLE.load(Ordering::Relaxed)
}

/// Drain and return every deferred bucket-3 site recorded so far this
/// compile. Called by the driver to render the end-of-compile notice.
pub fn take_deferred_eval_sites() -> Vec<DeferredEvalSite> {
    DYNAMIC_FUNCTION_REACHABLE.store(false, Ordering::Relaxed);
    if let Ok(mut v) = DEFERRED_IMPORT_BINDINGS.lock() {
        v.clear();
    }
    if let Ok(mut s) = SYMBOL_EXPORTS.lock() {
        s.clear();
    }
    EVAL_DEFERRED_SITES
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

/// #6559: non-draining peek — does this compile contain at least one deferred
/// dynamic-code site (`eval(...)` / `new Function(...)`)? The auto-optimize
/// runtime build consults this AFTER lowering (which records the sites) and
/// BEFORE the notice drain, to decide whether `libperry_runtime.a` must carry
/// the `dyn-eval` interpreter feature. Dynamic-`import(...)` and
/// unimplemented-API deferrals don't count — they never reach the Function
/// constructor. #10421: neither does a recorded site alone — see
/// [`note_dynamic_function_reachable`].
pub fn has_deferred_dynamic_code_sites() -> bool {
    DYNAMIC_FUNCTION_REACHABLE.load(Ordering::Relaxed)
        || DEFERRED_IMPORT_BINDINGS
            .lock()
            .map(|v| !v.is_empty())
            .unwrap_or(true)
        || EVAL_DEFERRED_SITES
            .lock()
            .map(|v| {
                v.iter()
                    .any(|s| s.kind.contains("eval") || s.kind.contains("Function"))
            })
            .unwrap_or(false)
}

/// The recorded `eval`/`Function` sites whose source is left to the
/// interpreter (not the constructor reached as a value: that only links it).
pub fn interpreted_source_sites() -> Vec<DeferredEvalSite> {
    EVAL_DEFERRED_SITES
        .lock()
        .map(|v| {
            v.iter()
                .filter(|s| s.kind.contains("eval") || s.kind.contains("Function"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Constant source folds ahead of this decision; unknown source executes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalDecision {
    Proceed,
    Interpret,
}

fn env_flag(name: &str) -> bool {
    match std::env::var(name) {
        Ok(v) => {
            let v = v.trim().to_ascii_lowercase();
            !matches!(v.as_str(), "" | "0" | "off" | "false" | "no")
        }
        Err(_) => false,
    }
}

/// Log a classified site under `PERRY_EVAL_DIAG`. No-op otherwise.
pub fn report(classification: &EvalClassification) {
    if eval_diag_enabled() {
        eprintln!("{}", classification.diag_line());
    }
}

/// Classify source for AOT lowering versus interpretation. Legacy strict-eval
/// settings do not refuse runtime source: its reach disables program proofs.
pub fn check_site(
    surface: EvalSurface,
    body_arg: Option<&ast::Expr>,
    source_file_path: &str,
    span: swc_common::Span,
) -> anyhow::Result<EvalDecision> {
    let classification = classify(surface, body_arg, source_file_path, span.lo.0);
    report(&classification);
    if !classification.is_refused() {
        return Ok(EvalDecision::Proceed);
    }

    // Runtime source is supported by the interpreter. Source reach, rather
    // than a strict/refusal flag, determines which closed-world proofs survive.

    // Retain the source-site record for diagnostics and interpreter selection.
    record_deferred_site(&classification);
    Ok(EvalDecision::Interpret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{clear_current_module_source, set_current_module_source};
    use std::sync::Mutex;
    use swc_common::{BytePos, Span};

    /// Serializes the tests that drain the process-global deferred-eval-site
    /// sink. `take_deferred_eval_sites()` is destructive (it drains the WHOLE
    /// sink), so two such tests running concurrently under the parallel
    /// `cargo test` harness steal each other's recorded sites — which flaked
    /// `unimplemented_defers_by_default_and_records_site` ("exactly one recorded
    /// site"). Each sink-touching test holds this lock across its push→take.
    static EVAL_SITE_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Acquire [`EVAL_SITE_TEST_LOCK`], tolerating poisoning from an unrelated
    /// panicking test — we only need the mutual exclusion, not protected data.
    fn lock_eval_sink() -> std::sync::MutexGuard<'static, ()> {
        EVAL_SITE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn enums(names: &[&str]) -> DeferredImports {
        DeferredImports {
            enum_receivers: names.iter().map(|n| n.to_string()).collect(),
            symbol_keys: Vec::new(),
        }
    }

    /// Deferred `X.Function` receivers count as a reach until the driver
    /// resolves them; an imported enum is none, anything else is one.
    #[test]
    fn deferred_enum_receivers_reach_until_resolved_as_enums() {
        let _guard = lock_eval_sink();
        let _ = take_deferred_eval_sites();
        defer_import_bindings("/m.ts", enums(&["SymbolFlags"]));
        assert!(has_deferred_dynamic_code_sites());
        resolve_deferred_import_bindings(|p, n| p == "/m.ts" && n == "SymbolFlags", |_, _| false);
        assert!(!has_deferred_dynamic_code_sites());

        defer_import_bindings("/m.ts", enums(&["SymbolFlags", "root"]));
        resolve_deferred_import_bindings(|_, n| n == "SymbolFlags", |_, _| false);
        assert!(has_deferred_dynamic_code_sites());
        let _ = take_deferred_eval_sites();
        assert!(!has_deferred_dynamic_code_sites());
    }

    /// Deferred computed keys count as a reach until the driver finds each
    /// bound to another module's symbol export.
    #[test]
    fn deferred_symbol_keys_reach_until_resolved_as_symbol_exports() {
        let _guard = lock_eval_sink();
        let _ = take_deferred_eval_sites();
        note_symbol_exports("/symbols.js", vec!["kRetry".into()]);
        assert!(is_symbol_export("/symbols.js", "kRetry"));
        assert!(!is_symbol_export("/symbols.js", "kOther"));
        let keys = |names: &[&str]| DeferredImports {
            enum_receivers: Vec::new(),
            symbol_keys: names.iter().map(|n| n.to_string()).collect(),
        };
        defer_import_bindings("/m.js", keys(&["kRetry"]));
        assert!(has_deferred_dynamic_code_sites());
        resolve_deferred_import_bindings(|_, _| false, |_, n| is_symbol_export("/symbols.js", n));
        assert!(!has_deferred_dynamic_code_sites());

        defer_import_bindings("/m.js", keys(&["kRetry", "kOther"]));
        resolve_deferred_import_bindings(|_, _| false, |_, n| is_symbol_export("/symbols.js", n));
        assert!(has_deferred_dynamic_code_sites());
        let _ = take_deferred_eval_sites();
        assert!(!is_symbol_export("/symbols.js", "kRetry"));
    }

    fn str_lit(s: &str) -> ast::Expr {
        ast::Expr::Lit(ast::Lit::Str(ast::Str {
            span: Span::new(BytePos(0), BytePos(0)),
            value: s.into(),
            raw: None,
        }))
    }

    /// A non-constant expression stand-in (any shape `const_string_of`
    /// can't fold) — `Invalid` needs only a span, so it dodges
    /// version-specific `Ident` constructors.
    fn non_const() -> ast::Expr {
        ast::Expr::Invalid(ast::Invalid {
            span: Span::new(BytePos(0), BytePos(0)),
        })
    }

    #[test]
    fn string_literal_body_is_const_foldable() {
        let body = str_lit("return a + b");
        let c = classify(EvalSurface::NewFunction, Some(&body), "/app/main.ts", 0);
        assert_eq!(c.bucket, EvalBucket::ConstFoldable);
        assert!(!c.is_refused());
        assert_eq!(c.package, None);
        assert_eq!(c.body_preview.as_deref(), Some("return a + b"));
    }

    #[test]
    fn absent_body_is_const_foldable() {
        // `new Function()` — empty function body, trivially constant.
        let c = classify(EvalSurface::NewFunction, None, "/app/main.ts", 0);
        assert_eq!(c.bucket, EvalBucket::ConstFoldable);
        assert_eq!(c.body_preview.as_deref(), Some(""));
    }

    #[test]
    fn runtime_body_in_user_source_is_runtime_unknown() {
        let body = non_const();
        let c = classify(EvalSurface::Eval, Some(&body), "/app/main.ts", 0);
        assert_eq!(c.bucket, EvalBucket::RuntimeUnknown);
        assert!(c.is_refused());
        assert_eq!(c.package, None);
        assert!(c.refusal_message().contains("user source"));
        assert!(c.refusal_message().contains("eval(...)"));
    }

    #[test]
    fn runtime_body_in_known_codegen_package_is_known_library() {
        let body = non_const();
        let path = "/proj/node_modules/fast-json-stringify/index.js";
        let c = classify(EvalSurface::NewFunction, Some(&body), path, 0);
        assert_eq!(c.bucket, EvalBucket::KnownLibraryCodegen);
        assert!(!c.is_refused());
        assert_eq!(c.package.as_deref(), Some("fast-json-stringify"));
    }

    #[test]
    fn runtime_body_in_unknown_package_is_runtime_unknown() {
        let body = non_const();
        let path = "/proj/node_modules/sketchy-pkg/dist/x.js";
        let c = classify(EvalSurface::FunctionCall, Some(&body), path, 0);
        assert_eq!(c.bucket, EvalBucket::RuntimeUnknown);
        assert!(c.is_refused());
        assert_eq!(c.package.as_deref(), Some("sketchy-pkg"));
        let msg = c.refusal_message();
        assert!(msg.contains("in package `sketchy-pkg`"));
    }

    #[test]
    fn known_codegen_with_const_body_prefers_const_foldable() {
        // Const body wins over the package match — a literal body is
        // compilable regardless of which package it lives in.
        let body = str_lit("return 1");
        let path = "/proj/node_modules/ajv/dist/x.js";
        let c = classify(EvalSurface::NewFunction, Some(&body), path, 0);
        assert_eq!(c.bucket, EvalBucket::ConstFoldable);
    }

    #[test]
    fn template_without_substitutions_is_const() {
        let body = ast::Expr::Tpl(ast::Tpl {
            span: Span::new(BytePos(0), BytePos(0)),
            exprs: vec![],
            quasis: vec![ast::TplElement {
                span: Span::new(BytePos(0), BytePos(0)),
                tail: true,
                cooked: Some("return 7".into()),
                raw: "return 7".into(),
            }],
        });
        let c = classify(EvalSurface::NewFunction, Some(&body), "/app/main.ts", 0);
        assert_eq!(c.bucket, EvalBucket::ConstFoldable);
        assert_eq!(c.body_preview.as_deref(), Some("return 7"));
    }

    #[test]
    fn constant_string_concatenation_folds() {
        // Test262's procedurally-generated eval cases split a body across
        // `+`-joined string literals; the whole argument is still a constant.
        let add = |l: ast::Expr, r: ast::Expr| {
            ast::Expr::Bin(ast::BinExpr {
                span: Span::new(BytePos(0), BytePos(0)),
                op: ast::BinaryOp::Add,
                left: Box::new(l),
                right: Box::new(r),
            })
        };
        // `'switch (1) {' + '  case 1:' + '}'`
        let expr = add(
            add(str_lit("switch (1) {"), str_lit("  case 1:")),
            str_lit("}"),
        );
        assert_eq!(
            const_string_of(&expr).as_deref(),
            Some("switch (1) {  case 1:}")
        );
        // A non-`+` operator, or a non-constant operand, does not fold.
        let sub = ast::Expr::Bin(ast::BinExpr {
            span: Span::new(BytePos(0), BytePos(0)),
            op: ast::BinaryOp::Sub,
            left: Box::new(str_lit("a")),
            right: Box::new(str_lit("b")),
        });
        assert_eq!(const_string_of(&sub), None);
        assert_eq!(const_string_of(&add(str_lit("a"), non_const())), None);
    }

    #[test]
    fn line_resolved_from_installed_module_source() {
        // Offset lands on line 3 (two newlines precede it).
        set_current_module_source("a\nb\nnew Function(x)\n".to_string());
        let offset = "a\nb\n".len() as u32;
        let body = non_const();
        let c = classify(
            EvalSurface::NewFunction,
            Some(&body),
            "/app/main.ts",
            offset,
        );
        assert_eq!(c.line, 3);
        assert_eq!(c.location(), "/app/main.ts:3");
        assert!(c.refusal_message().contains("/app/main.ts:3"));
        clear_current_module_source();
    }

    #[test]
    fn long_body_preview_truncated() {
        let long = "x".repeat(100);
        let body = str_lit(&long);
        let c = classify(EvalSurface::NewFunction, Some(&body), "/app/main.ts", 0);
        let p = c.body_preview.unwrap();
        assert!(p.ends_with('…'));
        assert_eq!(p.chars().count(), 49); // 48 chars + ellipsis
    }

    #[test]
    fn deferred_runtime_error_message_names_surface_and_location() {
        let body = non_const();
        let c = classify(EvalSurface::NewFunction, Some(&body), "/app/x.ts", 0);
        let msg = c.deferred_runtime_error_message();
        assert!(msg.contains("new Function()"));
        assert!(msg.contains("ahead-of-time compiled binary"));
        assert!(msg.contains("/app/x.ts"));

        let body = non_const();
        let c = classify(EvalSurface::Eval, Some(&body), "/app/x.ts", 0);
        assert!(c.deferred_runtime_error_message().contains("eval()"));
    }

    /// Default (non-strict) mode: a runtime-unknown site defers to a
    /// throw-on-reach value AND is recorded for the end-of-compile notice.
    #[test]
    fn default_mode_defers_runtime_unknown_and_records_site() {
        let _sink_guard = lock_eval_sink();
        set_eval_strict_mode(false);
        // Use a unique path so this test's recorded site is identifiable even
        // if other tests push to the process-global sink concurrently.
        let path = "/app/default_mode_defers_fixture.ts";
        let span = Span::new(BytePos(0), BytePos(0));
        let body = non_const();
        let decision = check_site(EvalSurface::Eval, Some(&body), path, span).expect("no error");
        assert_eq!(decision, EvalDecision::Interpret);
        let sites = take_deferred_eval_sites();
        let mine: Vec<_> = sites.iter().filter(|s| s.location.contains(path)).collect();
        assert_eq!(mine.len(), 1, "exactly one recorded site for {path}");
        assert_eq!(mine[0].kind, "eval(...)");
    }

    /// #10421: a Function constructor reached without a recorded site still
    /// selects the `dyn-eval` runtime.
    #[test]
    fn noted_dynamic_function_reach_needs_the_interpreter() {
        note_dynamic_function_reachable();
        assert!(has_deferred_dynamic_code_sites());
    }

    /// Legacy strict-eval settings must not refuse executable source.
    #[test]
    fn legacy_strict_mode_interprets_runtime_unknown() {
        let _sink_guard = lock_eval_sink();
        // PERRY_ALLOW_EVAL would force non-strict; only assert when unset.
        if eval_override_enabled() {
            return;
        }
        set_eval_strict_mode(true);
        let span = Span::new(BytePos(0), BytePos(0));
        let body = non_const();
        let path = "/app/strict_refuses_fixture.ts";
        let res = check_site(EvalSurface::Eval, Some(&body), path, span);
        assert_eq!(res.unwrap(), EvalDecision::Interpret);
        assert!(take_deferred_eval_sites()
            .iter()
            .any(|s| s.location.contains(path)));
        set_eval_strict_mode(false); // restore for sibling tests on this thread
    }

    /// Const-foldable sites always proceed regardless of mode.
    #[test]
    fn const_foldable_always_proceeds() {
        set_eval_strict_mode(true);
        let span = Span::new(BytePos(0), BytePos(0));
        let body = str_lit("return 1");
        let decision = check_site(EvalSurface::NewFunction, Some(&body), "/app/main.ts", span)
            .expect("const-foldable never errors");
        assert_eq!(decision, EvalDecision::Proceed);
        set_eval_strict_mode(false);
    }

    /// `PERRY_ALLOW_EVAL` forces non-strict even when strict is requested.
    #[test]
    fn allow_eval_env_forces_non_strict() {
        // Only meaningful when the env var is actually set; otherwise the
        // back-compat alias has nothing to override and we skip.
        if !eval_override_enabled() {
            return;
        }
        set_eval_strict_mode(true);
        assert!(
            !eval_strict_mode(),
            "PERRY_ALLOW_EVAL must force non-strict"
        );
    }

    // ---- #5245: unimplemented-API gate decision ----

    /// Default (non-strict) mode: an unimplemented-API site defers to a
    /// throw-on-reach value AND is recorded for the end-of-compile notice with
    /// the `"unimplemented API"` kind.
    #[test]
    fn unimplemented_defers_by_default_and_records_site() {
        let _sink_guard = lock_eval_sink();
        // PERRY_ALLOW_UNIMPLEMENTED forces defer regardless — fine for this
        // (defer) assertion either way, so no skip needed.
        set_unimplemented_strict_mode(false);
        // Unique location so this test's recorded site is identifiable even if
        // sibling tests push to the process-global sink concurrently.
        let loc = "/app/unimpl_defers_fixture.ts:42";
        let decision = check_unimplemented_api(
            "`process.binding` is not implemented (#463)",
            "process.binding",
            loc,
            0,
        );
        match decision {
            UnimplementedDecision::DeferToRuntimeError(msg) => {
                assert!(msg.contains("process.binding"), "msg: {msg}");
                assert!(msg.contains("ahead-of-time"), "msg: {msg}");
                assert!(msg.contains(loc), "msg: {msg}");
            }
            other => panic!("expected defer, got {other:?}"),
        }
        let sites = take_deferred_eval_sites();
        let mine: Vec<_> = sites.iter().filter(|s| s.location == loc).collect();
        assert_eq!(mine.len(), 1, "exactly one recorded site for {loc}");
        assert_eq!(mine[0].kind, UNIMPLEMENTED_API_KIND);
        // #7204: the recorded site must name the symbol. The notice used to
        // print only `unimplemented API   <file:line>`, which told a reader
        // nothing about what had gone missing.
        assert_eq!(mine[0].detail.as_deref(), Some("process.binding"));
    }

    /// Every **bundled npm shim** the live registry currently holds: a
    /// `NATIVE_MODULES` specifier that is neither a Node builtin nor a
    /// Perry-owned surface. Exactly the set `shimmed_package_module` is
    /// supposed to resolve.
    ///
    /// Derived, never spelled out. Native npm-package bindings are being
    /// stripped one PR at a time — #10765 took `dayjs`, `qs`, `fastify`,
    /// `date-fns`, `rate-limiter-flexible` and `node-cron` in a single
    /// commit — so a package name hardcoded into a test here is a red
    /// `cargo-test` scheduled for whoever removes that package next, on a PR
    /// that did not cause it.
    ///
    /// Clears the `compilePackages` override first: `is_native_module`
    /// consults a thread-local one, and the lib tests share a thread under
    /// `RUST_TEST_THREADS=1`.
    fn live_bundled_npm_shims() -> Vec<&'static str> {
        crate::ir::clear_compile_packages_override();
        crate::ir::NATIVE_MODULES
            .iter()
            .copied()
            .filter(|m| !crate::ir::is_node_builtin_module(m))
            .filter(|m| *m != "perry" && !m.starts_with("perry/"))
            .collect()
    }

    /// A member of a **bundled npm shim** carries the `perry.compilePackages`
    /// remedy — in the recorded notice site AND in the message the deferred
    /// site throws.
    ///
    /// This is the actionable half of #7204. Perry serves a shimmed package
    /// from its own partial implementation instead of the installed one; when
    /// that implementation is missing the member the program calls, the user's
    /// fix is one `compilePackages` entry, and nothing in the old diagnostic
    /// said so. `_.omit(headers, ['host'])` — a real Socket Firewall call on
    /// every proxied request — is exactly this shape; the subject below is
    /// taken from [`live_bundled_npm_shims`] rather than named, because
    /// `lodash` is itself a removal candidate.
    #[test]
    fn shimmed_npm_member_carries_the_compile_packages_remedy() {
        let _sink_guard = lock_eval_sink();
        set_unimplemented_strict_mode(false);
        let module = *live_bundled_npm_shims()
            .first()
            .expect("NATIVE_MODULES must still hold at least one bundled npm shim");
        let api = format!("{module}.definitelyNotAShimmedMember");
        let loc = "/app/shim_remedy_fixture.ts:3";
        let decision =
            check_unimplemented_api(&format!("`{api}` is not implemented (#463)"), &api, loc, 0);
        match decision {
            UnimplementedDecision::DeferToRuntimeError(msg) => {
                assert!(msg.contains(&api), "msg: {msg}");
                assert!(msg.contains("perry.compilePackages"), "msg: {msg}");
                assert!(msg.contains("bundled native shim"), "msg: {msg}");
            }
            other => panic!("expected defer, got {other:?}"),
        }
        let sites = take_deferred_eval_sites();
        let mine: Vec<_> = sites.iter().filter(|s| s.location == loc).collect();
        assert_eq!(mine.len(), 1, "exactly one recorded site for {loc}");
        assert_eq!(mine[0].detail.as_deref(), Some(api.as_str()));
        let remedy = mine[0]
            .remedy
            .as_deref()
            .expect("a shimmed npm member must carry a remedy");
        assert!(remedy.contains("compilePackages"), "remedy: {remedy}");
        assert!(
            remedy.contains(&format!("\"{module}\"")),
            "remedy: {remedy}"
        );
    }

    /// The remedy applies to bundled npm shims ONLY.
    ///
    /// A Node builtin has no npm source to compile instead, and neither does a
    /// Perry-owned module, so suggesting `compilePackages` for either would
    /// send the user chasing a fix that cannot exist. Deep labels
    /// (`crypto.subtle.digest`) resolve to a module name that isn't in
    /// `NATIVE_MODULES` and fall through the same way.
    ///
    /// The positive half is derived from the live registry (see
    /// [`live_bundled_npm_shims`]); the negative half stays literal on
    /// purpose, because those are *categories* — a Node builtin, a `node:`
    /// spelling, a Perry surface, a deep label, an unshimmed package — and
    /// each one pins a distinct branch of `shimmed_package_module`. Between
    /// them the two halves are what keeps this test able to fail in both
    /// directions.
    #[test]
    fn remedy_is_scoped_to_bundled_npm_shims() {
        let shims = live_bundled_npm_shims();
        assert!(
            !shims.is_empty(),
            "no bundled npm shim is left in NATIVE_MODULES, so `shimmed_package_module` can no \
             longer return Some and the compilePackages remedy is dead code — delete the remedy \
             and this test rather than re-pointing this assertion"
        );
        for module in shims {
            let api = format!("{module}.definitelyNotAShimmedMember");
            assert_eq!(
                shimmed_package_module(&api),
                Some(module),
                "{api} must offer a compilePackages remedy"
            );
            let remedy =
                shimmed_package_remedy(&api).unwrap_or_else(|| panic!("{api} must carry a remedy"));
            assert!(
                remedy.contains(&format!("\"{module}\"")),
                "remedy: {remedy}"
            );
        }

        for api in [
            // Node builtins — nothing to compile from npm.
            "fs.bogus",
            "process.binding",
            "crypto.hmacSha256",
            // `node:`-prefixed spelling of the same.
            "node:fs.bogus",
            // Perry-owned surfaces.
            "perry.notReal",
            "perry/gc.notReal",
            // Deeper namespaces, and modules Perry doesn't shim at all.
            "crypto.subtle.digest",
            "some-random-package.thing",
            // No dot at all.
            "bareword",
        ] {
            assert_eq!(
                shimmed_package_module(api),
                None,
                "{api} must not offer a compilePackages remedy"
            );
            assert_eq!(shimmed_package_remedy(api), None, "{api}");
            assert!(
                !unimplemented_runtime_error_message(api, "f.ts:1").contains("compilePackages"),
                "{api}"
            );
        }
    }

    /// Strict-unimplemented mode: an unimplemented-API site is refused (the
    /// caller raises the hard `#463` error) and records no notice site.
    #[test]
    fn unimplemented_refuses_in_strict_mode() {
        let _sink_guard = lock_eval_sink();
        // PERRY_ALLOW_UNIMPLEMENTED would force defer; only assert when unset.
        if unimplemented_override_enabled() {
            return;
        }
        set_unimplemented_strict_mode(true);
        let loc = "/app/unimpl_strict_fixture.ts:7";
        let decision = check_unimplemented_api("refusal", "fs.bogus", loc, 0);
        assert_eq!(decision, UnimplementedDecision::Refuse);
        assert!(
            !take_deferred_eval_sites().iter().any(|s| s.location == loc),
            "strict mode must not record a notice site"
        );
        set_unimplemented_strict_mode(false); // restore for sibling tests
    }

    /// `PERRY_ALLOW_UNIMPLEMENTED` forces non-strict even when strict is set.
    #[test]
    fn allow_unimplemented_env_forces_non_strict() {
        if !unimplemented_override_enabled() {
            return;
        }
        set_unimplemented_strict_mode(true);
        assert!(
            !unimplemented_strict_mode(),
            "PERRY_ALLOW_UNIMPLEMENTED must force non-strict"
        );
    }
}
