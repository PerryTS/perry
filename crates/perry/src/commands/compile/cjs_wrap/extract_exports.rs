//! `module.exports = …` / `exports.X = …` detection and key extraction.

use super::detect::CodeText;
use super::*;

/// Issue #665: detect `module.exports = <BareIdentifier>;` patterns. Returns
/// `Some(name)` when at least one such assignment exists and every
/// `module.exports = ...` assignment in the source targets the same bare
/// identifier. Returns `None` if there are no such assignments, if multiple
/// assignments disagree, or if any assignment is to a non-identifier (object
/// literal, call, member expression, etc.) — those cases need the IIFE's
/// `module.exports` machinery to resolve correctly.
pub fn extract_single_module_exports_assignment(source: &str) -> Option<String> {
    // Issue #5275: also accept the bracket/computed-string-literal form
    // `module['exports'] = X` / `module["exports"] = X`, equivalent to the
    // dot form. A genuinely dynamic `module[k] = X` (non-string-literal key)
    // is NOT matched and stays on the runtime `_cjs` path.
    let re = perry_perex::tooling::Regex::new(
        r#"(?m)^[^\S\n]*module(?:\.exports|\[\s*'exports'\s*\]|\[\s*"exports"\s*\])\s*=\s*([^;\n]+?)\s*;?\s*$"#,
    )
    .ok()?;
    let ident_re = perry_perex::tooling::Regex::new(r#"^[A-Za-z_$][A-Za-z0-9_$]*$"#).ok()?;
    let code = CodeText::of(source);
    let mut found: Option<String> = None;
    for cap in re.captures_iter(source) {
        if !code.holds(cap.get(0)?.range()) {
            continue;
        }
        let rhs = cap.get(1)?.as_str().trim();
        if !ident_re.is_match(rhs) {
            return None;
        }
        match &found {
            Some(prev) if prev != rhs => return None,
            Some(_) => {}
            None => found = Some(rhs.to_string()),
        }
    }
    found
}

/// True when the module's export names cannot be read from its source: some
/// `module.exports = …` assignment's value is neither an object literal nor a
/// bare identifier (a call such as a UMD `factory(…)`, a `require`, a member
/// expression, …). The names an importer asks of such a module are then
/// exported from its `module.exports` object (see
/// `CompilationContext::cjs_demanded_exports`). `exports.X = …` writes and
/// `module.exports = { … }` literals list the names completely, and
/// `module.exports = binding` keeps Node's rule: a name its export scan does
/// not list is a missing export (#10433).
pub fn module_exports_is_opaque(source: &str) -> bool {
    // Each assigned value up to the end of its statement; `==`/`===`
    // comparisons fail the `[^=\s]` after the single `=`.
    let Ok(re) = perry_perex::tooling::Regex::new(
        r#"\bmodule(?:\.exports|\[\s*'exports'\s*\]|\[\s*"exports"\s*\])\s*=\s*([^=\s][^;\n]*)"#,
    ) else {
        return false;
    };
    let Ok(binding) = perry_perex::tooling::Regex::new(r#"^[A-Za-z_$][A-Za-z0-9_$]*$"#) else {
        return false;
    };
    let code = CodeText::of(source);
    re.captures_iter(source).any(|cap| {
        let written = cap.get(0).is_some_and(|m| code.holds(m.range()));
        written
            && cap.get(1).is_some_and(|value| {
                let value = value.as_str().trim();
                !value.starts_with('{') && !binding.is_match(value)
            })
    })
}

/// Return the set of specs `SPEC` for which this module is a *trivial
/// re-export wrapper* — i.e. it contains a `module.exports = require('SPEC')`
/// (or bare `exports = require('SPEC')`) assignment, optionally inside a
/// conditional (`if (...) module.exports = require('SPEC')`). Such a module
/// has no exports of its own; its public surface IS the target's, so the
/// wrap layer must forward the target's named exports.
///
/// Crucially, a module that merely `require()`s a sibling for its OWN use
/// (`const { t } = require('./re')`, then defines a class) is NOT a
/// re-export wrapper of `./re` and must NOT inherit `./re`'s export names —
/// doing so emits a spurious `export const t = _cjs.t;` that both shadows
/// the module's own `t` binding and resolves to `undefined` (the target's
/// names aren't on THIS module's `exports`). This is the semver
/// `Cannot read properties of undefined (reading 'COMPARATOR')` root:
/// `classes/comparator.js` requires `../internal/re` for `re`/`t`, and the
/// old unconditional recursion forwarded re.js's `t`/`re`/`src`/`safeRe`
/// names as undefined module-scope consts.
pub fn module_reexport_specs(source: &str) -> Vec<String> {
    // `module.exports = require('SPEC')` or `exports = require('SPEC')`.
    // Allow leading whitespace (conditional bodies are indented) and an
    // optional one-line `if (...)` / `else` prefix on the same line. The
    // RHS must be EXACTLY a `require(...)` call (no member access /
    // additional operators), so `module.exports = require('x').foo` or
    // `module.exports = { ...require('x') }` are excluded — those are not
    // pure re-exports.
    // The require(...) call must be the ENTIRE right-hand side. The regex
    // matches `(?:module.)?exports = require('SPEC')` with an optional
    // trailing `;`; the capture group 0's end is then checked to ensure the
    // next non-whitespace byte is a statement boundary (`;`, `}`, newline, or
    // end of source) — so `module.exports = require('x').foo` and
    // `module.exports = { ...require('x') }` are rejected (a `.` / `}` from a
    // surrounding object would follow without an intervening boundary). The
    // `regex` crate has no lookahead, hence the post-match boundary probe.
    let re = perry_perex::tooling::Regex::new(
        r#"(?m)(?:^|[;{}]|\belse\b|\)\s*)\s*(?:module\.)?exports\s*=\s*require\s*\(\s*['"]([^'"]+)['"]\s*\)\s*;?"#,
    )
    .unwrap();
    let bytes = source.as_bytes();
    let code = CodeText::of(source);
    let mut specs: Vec<String> = Vec::new();
    for cap in re.captures_iter(source) {
        let Some(spec) = cap.get(1) else { continue };
        let whole = cap.get(0).unwrap();
        if !code.holds(whole.range()) {
            continue;
        }
        // Probe the first non-whitespace byte after the match.
        let mut e = whole.end();
        while e < bytes.len() && (bytes[e] == b' ' || bytes[e] == b'\t') {
            e += 1;
        }
        let boundary = e >= bytes.len() || matches!(bytes[e], b';' | b'}' | b'\n' | b'\r');
        if !boundary {
            continue;
        }
        let s = spec.as_str().to_string();
        if !specs.contains(&s) {
            specs.push(s);
        }
    }
    specs
}

/// Issue #665 follow-up: detect `(?:module\.)?exports\.NAME = require('SPEC')`
/// patterns and return `(name, spec)` pairs. Order is preserved and duplicates
/// (same NAME) are dropped on the first occurrence. If the same NAME also
/// appears with a non-`require(...)` RHS anywhere else in the source, the
/// pair is dropped — we don't want to forward a name that the file later
/// reassigns to a non-default-import value.
///
/// Matches both `exports.X = require('Y')` and `module.exports.X = require('Y')`.
/// Skips `__esModule` (the Babel/tsc interop marker; never user-meaningful).
pub fn extract_named_exports_from_require(source: &str) -> Vec<(String, String)> {
    let require_re = perry_perex::tooling::Regex::new(
        r#"(?m)^[^\S\n]*(?:module\.)?exports\.([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*require\s*\(\s*['"]([^'"]+)['"]\s*\)\s*;?\s*$"#,
    )
    .unwrap();
    // Any non-require assignment to the same `exports.X` should disqualify
    // the direct-reexport: the file is doing something more interesting and
    // we'd be skipping that runtime value if we routed through the import.
    let other_re = perry_perex::tooling::Regex::new(
        r#"(?m)^[^\S\n]*(?:module\.)?exports\.([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.+?)\s*;?\s*$"#,
    )
    .unwrap();

    let code = CodeText::of(source);
    let in_code =
        |cap: &perry_perex::tooling::Captures| cap.get(0).is_some_and(|m| code.holds(m.range()));
    let mut found: Vec<(String, String)> = Vec::new();
    let mut seen_names: Vec<String> = Vec::new();
    for cap in require_re.captures_iter(source).filter(in_code) {
        if let (Some(name), Some(spec)) = (cap.get(1), cap.get(2)) {
            let name = name.as_str().to_string();
            if name == "__esModule" {
                continue;
            }
            if seen_names.contains(&name) {
                continue;
            }
            seen_names.push(name.clone());
            found.push((name, spec.as_str().to_string()));
        }
    }
    if found.is_empty() {
        return found;
    }
    // Filter out any name that ALSO appears with a non-require RHS. Walk the
    // looser regex; if a name we matched has an RHS that doesn't start with
    // `require(`, drop the pair.
    let mut disqualified: Vec<String> = Vec::new();
    for cap in other_re.captures_iter(source).filter(in_code) {
        if let (Some(name), Some(rhs)) = (cap.get(1), cap.get(2)) {
            let name = name.as_str();
            if seen_names.iter().any(|n| n == name) {
                let rhs = rhs.as_str().trim();
                if !rhs.starts_with("require") {
                    disqualified.push(name.to_string());
                }
            }
        }
    }
    found.retain(|(n, _)| !disqualified.contains(n));
    found
}

/// Issue #665 follow-up (object-literal aggregator): detect the published
/// `rate-limiter-flexible/index.js` shape —
///
/// ```js
/// const RateLimiterMemory = require('./lib/RateLimiterMemory');
/// const RateLimiterRedis  = require('./lib/RateLimiterRedis');
/// module.exports = {
///   RateLimiterMemory,
///   RateLimiterRedis,
///   // ...
/// };
/// ```
///
/// Returns `(exported_name, require_spec)` pairs. Shorthand `{ X }` and longhand
/// `{ X: Y }` are both supported (for longhand, the RHS identifier is what
/// gets looked up against the require-alias table). The consumer's `import
/// { X } from "pkg"` then resolves through the emitted `export { _req_N as X }`
/// directly to the leaf module's default export — which compile.rs's
/// Export::Named arm propagates class identity through, so prototype methods
/// survive the indirection.
///
/// Edge cases skipped (left for the `_cjs.X` fallback):
///   - Computed keys (`[foo]: bar`).
///   - Spreads (`...obj`).
///   - Method definitions (`X() { ... }`).
///   - RHS expressions other than a bare identifier.
///   - Any case where the alias name doesn't match a `const|let|var X = require(...)`
///     binding elsewhere in the file.
///   - Multiple `module.exports = { ... }` assignments — we only inspect the
///     last one, since later assignments overwrite earlier ones at runtime.
pub fn extract_object_literal_exports_from_require(source: &str) -> Vec<(String, String)> {
    // Locate the LAST `module.exports = {` or `exports = {` (case where the file
    // reassigns the whole exports object). Anchored at start-of-line. We use
    // `rfind`-style behavior because later assignments win at runtime.
    let header_re =
        perry_perex::tooling::Regex::new(r#"(?m)^[^\S\n]*(?:module\.exports|exports)\s*=\s*\{"#)
            .unwrap();
    let code = CodeText::of(source);
    let last_match = (header_re.find_iter(source))
        .filter(|m| code.holds(m.range()))
        .last();
    let m = match last_match {
        Some(m) => m,
        None => return Vec::new(),
    };
    let bytes = source.as_bytes();
    // The `{` is the last char of the match.
    let mut p = m.end() - 1;
    if p >= bytes.len() || bytes[p] != b'{' {
        return Vec::new();
    }
    // Brace-balanced scan to find the matching `}`.
    let body_start = p + 1;
    let mut depth: i32 = 1;
    p = body_start;
    while p < bytes.len() && depth > 0 {
        match bytes[p] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'"' | b'\'' => {
                let quote = bytes[p];
                p += 1;
                while p < bytes.len() && bytes[p] != quote {
                    if bytes[p] == b'\\' && p + 1 < bytes.len() {
                        p += 2;
                        continue;
                    }
                    p += 1;
                }
            }
            b'`' => {
                p += 1;
                while p < bytes.len() && bytes[p] != b'`' {
                    if bytes[p] == b'\\' && p + 1 < bytes.len() {
                        p += 2;
                        continue;
                    }
                    p += 1;
                }
            }
            b'/' if p + 1 < bytes.len() && bytes[p + 1] == b'/' => {
                p += 2;
                while p < bytes.len() && bytes[p] != b'\n' {
                    p += 1;
                }
            }
            b'/' if p + 1 < bytes.len() && bytes[p + 1] == b'*' => {
                p += 2;
                while p + 1 < bytes.len() && !(bytes[p] == b'*' && bytes[p + 1] == b'/') {
                    p += 1;
                }
                if p + 1 < bytes.len() {
                    p += 2;
                }
            }
            _ => {}
        }
        if depth == 0 {
            break;
        }
        p += 1;
    }
    if depth != 0 || p <= body_start {
        return Vec::new();
    }
    let body = match std::str::from_utf8(&bytes[body_start..p]) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };

    // Build alias -> spec map from `const|let|var X = require('Y')` bindings.
    let alias_re = perry_perex::tooling::Regex::new(
        r#"(?m)^[^\S\n]*(?:var|const|let)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*require\s*\(\s*['"]([^'"]+)['"]\s*\)\s*;?"#,
    )
    .unwrap();
    let mut alias_to_spec: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for cap in alias_re.captures_iter(source) {
        if !cap.get(0).is_some_and(|m| code.holds(m.range())) {
            continue;
        }
        if let (Some(name), Some(spec)) = (cap.get(1), cap.get(2)) {
            // First binding wins (matches JS hoisting / shadowing semantics).
            alias_to_spec
                .entry(name.as_str().to_string())
                .or_insert_with(|| spec.as_str().to_string());
        }
    }
    if alias_to_spec.is_empty() {
        return Vec::new();
    }

    // Split body into top-level entries (comma-separated, brace-balanced).
    let mut entries: Vec<String> = Vec::new();
    let body_bytes = body.as_bytes();
    let mut entry_start = 0usize;
    let mut bdepth: i32 = 0;
    let mut q = 0usize;
    while q < body_bytes.len() {
        match body_bytes[q] {
            b'{' | b'[' | b'(' => bdepth += 1,
            b'}' | b']' | b')' => bdepth -= 1,
            b'"' | b'\'' => {
                let quote = body_bytes[q];
                q += 1;
                while q < body_bytes.len() && body_bytes[q] != quote {
                    if body_bytes[q] == b'\\' && q + 1 < body_bytes.len() {
                        q += 2;
                        continue;
                    }
                    q += 1;
                }
            }
            b'`' => {
                q += 1;
                while q < body_bytes.len() && body_bytes[q] != b'`' {
                    if body_bytes[q] == b'\\' && q + 1 < body_bytes.len() {
                        q += 2;
                        continue;
                    }
                    q += 1;
                }
            }
            b'/' if q + 1 < body_bytes.len() && body_bytes[q + 1] == b'/' => {
                while q < body_bytes.len() && body_bytes[q] != b'\n' {
                    q += 1;
                }
                continue;
            }
            b'/' if q + 1 < body_bytes.len() && body_bytes[q + 1] == b'*' => {
                q += 2;
                while q + 1 < body_bytes.len()
                    && !(body_bytes[q] == b'*' && body_bytes[q + 1] == b'/')
                {
                    q += 1;
                }
                if q + 1 < body_bytes.len() {
                    q += 2;
                }
                continue;
            }
            b',' if bdepth == 0 => {
                let entry = body[entry_start..q].trim().to_string();
                if !entry.is_empty() {
                    entries.push(entry);
                }
                entry_start = q + 1;
            }
            _ => {}
        }
        q += 1;
    }
    let tail = body[entry_start..].trim().to_string();
    if !tail.is_empty() {
        entries.push(tail);
    }

    // Parse each entry as shorthand `X` or longhand `X: Y` (Y must be a bare ident).
    let shorthand_re = perry_perex::tooling::Regex::new(r#"^[A-Za-z_$][A-Za-z0-9_$]*$"#).unwrap();
    let longhand_re = perry_perex::tooling::Regex::new(
        r#"^([A-Za-z_$][A-Za-z0-9_$]*)\s*:\s*([A-Za-z_$][A-Za-z0-9_$]*)$"#,
    )
    .unwrap();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for entry in entries {
        // Strip trailing line/block comments and the trailing comma we might
        // have included.
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if shorthand_re.is_match(entry) {
            if entry == "__esModule" {
                continue;
            }
            if let Some(spec) = alias_to_spec.get(entry) {
                if seen.insert(entry.to_string()) {
                    out.push((entry.to_string(), spec.clone()));
                }
            }
        } else if let Some(cap) = longhand_re.captures(entry) {
            let key = cap.get(1).unwrap().as_str();
            let val = cap.get(2).unwrap().as_str();
            if key == "__esModule" {
                continue;
            }
            if let Some(spec) = alias_to_spec.get(val) {
                if seen.insert(key.to_string()) {
                    out.push((key.to_string(), spec.clone()));
                }
            }
        }
        // Anything else (computed keys, spreads, methods, expressions) is
        // intentionally skipped — those need the `_cjs.X` runtime path.
    }
    out
}

/// Extract named-export patterns from CJS source. These are value bindings,
/// including properties installed by accessors or by later function calls.
///
///   1. `exports.X = ...` and `module.exports.X = ...` — the canonical CJS
///      named-export form. Skips `__esModule` (the interop marker injected
///      by Babel/TypeScript that consumers use to detect "this is a CJS
///      module pretending to be ESM" — we don't want to re-export a boolean
///      as if it were a named binding).
///   2. `module.exports = { X, Y, fn: someFn }` — object-literal assignment
///      to `module.exports`. Issue #624: the synthetic-package shape that
///      hand-written CJS code typically uses (and that React's transpiled
///      output occasionally falls back to) was unsupported, so the consumer
///      `import { X } from "pkg"` link-failed because no named export was
///      ever extracted.
///
/// esbuild's `__export(target, { X: () => value })` helper form is also
/// recognized. The helper installs getters on `target`, which is later passed
/// through `__toCommonJS` into `module.exports`.
pub fn extract_exports_from_source(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    for_each_export_write(source, &mut |name, _| {
        if name == "__esModule" {
            return;
        }
        // Issue #845: skip JS reserved words. `export const default = _cjs.default;`
        // (and other reserved-word forms) is invalid syntax — the named-export
        // emission emits `export const <NAME> = _cjs.<NAME>;`, which fails to
        // parse if `<NAME>` isn't a valid binding identifier. `default` is the
        // common real-world case (pino: `module.exports.default = pino` —
        // ESM-interop convention). The default export is already covered by
        // the separate `export default _cjs;` statement, so skipping `default`
        // here doesn't lose any export. Reserved words other than `default`
        // are extremely rare as CJS export names but would parse-fail the
        // same way, so filter them all.
        if is_js_reserved_word(name) {
            return;
        }
        let owned = name.to_string();
        if !names.contains(&owned) {
            names.push(owned);
        }
    });
    names
}

/// The export keys this module STORES a value under (`exports.X = …`,
/// `exports["X"] = …`, an object-literal entry, an esbuild `__export` body):
/// the keys the born `exports` layout declares. A key whose every recognized
/// write is an `Object.defineProperty` descriptor is an accessor or an
/// attributed property, never a slot store: declared, it would only hold the
/// hole until the define, which then moves the object to its overflow to keep
/// definition order (`layout_desc::prepare_hole_define`). Undeclared, the
/// define claims the key in the object's own list with its attributes, as a
/// computed-key define (`_export`, webpack `.d`) does.
pub fn extract_stored_exports_from_source(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    for_each_export_write(source, &mut |name, value| {
        if value.is_some() && !names.iter().any(|n: &String| n == name) {
            names.push(name.to_string());
        }
    });
    names
}

/// The keys the born `exports` object declares: those the module stores on
/// that object. A module that replaces `module.exports` publishes what it
/// assigned instead; its initial object holds only what is written through
/// the bare `exports` binding (`exports.X = …`, `exports["X"] = …`), not the
/// keys of the replacement or of `module.exports.X = …` writes after it.
pub fn extract_initial_object_exports(source: &str) -> Vec<String> {
    let stored = extract_stored_exports_from_source(source);
    let replace_re =
        perry_perex::tooling::Regex::new(r"(?:^|[^A-Za-z0-9_$.])module\.exports\s*=(?:[^=]|$)")
            .expect("module.exports replacement regex");
    let code = CodeText::of(source);
    if !source.contains("module.exports")
        || !(replace_re.find_iter(source)).any(|m| code.holds(m.range()))
    {
        return stored;
    }
    let alias_re = perry_perex::tooling::Regex::new(
        r#"(?:^|[^A-Za-z0-9_$.])exports(?:\.([A-Za-z_$][A-Za-z0-9_$]*)|\[\s*['"]([A-Za-z_$][A-Za-z0-9_$]*)['"]\s*\])\s*=(?:[^=]|$)"#,
    )
    .expect("exports alias write regex");
    let alias: Vec<String> = alias_re
        .captures_iter(source)
        .filter(|c| c.get(0).is_some_and(|m| code.holds(m.range())))
        .filter_map(|c| {
            c.get(1)
                .or_else(|| c.get(2))
                .map(|m| m.as_str().to_string())
        })
        .collect();
    stored
        .into_iter()
        .filter(|name| alias.contains(name))
        .collect()
}

/// True when this module provably puts its own top-level binding `name` on
/// `exports` under the key `name`: at least one recognized export write of
/// that key exists, and every one of them stores exactly the bare identifier
/// `name` (`exports.X = X`, `module.exports = { X }`, `{ X: X }`, or
/// esbuild's `__export(t, { X: () => X })`). Any other write of the key (a
/// different value, a defineProperty descriptor) refutes it. Only then may
/// the wrap surface the key as the binding itself (`export { X }`); otherwise
/// the key's value is read from `module.exports`.
pub fn export_key_is_own_binding(source: &str, name: &str) -> bool {
    let mut proven = false;
    let mut refuted = false;
    for_each_export_write(source, &mut |key, value| {
        if key != name {
            return;
        }
        if value.is_some_and(|value| value_is_bare_identifier(value, name)) {
            proven = true;
        } else {
            refuted = true;
        }
    });
    proven && !refuted
}

/// Does the expression text `value` (which may run on to the end of the
/// source) consist of exactly the identifier `name`? The identifier must end
/// the expression: the next token is a statement or list terminator, or an
/// ASI line break followed by a token that cannot continue the expression.
fn value_is_bare_identifier(value: &str, name: &str) -> bool {
    let Some(rest) = value.trim_start().strip_prefix(name) else {
        return false;
    };
    let after = rest.trim_start_matches([' ', '\t']);
    let Some(&next) = after.as_bytes().first() else {
        return true;
    };
    if matches!(next, b';' | b',' | b'}' | b')') {
        return true;
    }
    if !matches!(next, b'\n' | b'\r') {
        return false;
    }
    let following = after.trim_start();
    let Some(&first) = following.as_bytes().first() else {
        return true;
    };
    let word_len = following
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
        .count();
    let word = &following[..word_len];
    ((first.is_ascii_alphabetic() || first == b'_' || first == b'$')
        && word != "in"
        && word != "instanceof")
        || matches!(first, b';' | b'}')
}

/// Calls `out(key, value)` for every recognized write of a named export key.
/// `value` is the written expression's text (for an assignment, the source
/// from after its `=` on; for an object-literal entry, the entry's value; for
/// an esbuild getter, the getter's body expression), or `None` when the shape
/// does not show the stored value textually (a defineProperty descriptor).
fn for_each_export_write(source: &str, out: &mut dyn FnMut(&str, Option<&str>)) {
    let code = CodeText::of(source);
    // Shape 1: `exports.X = ...` / `module.exports.X = ...`
    // The boundary class excludes `.` so `e.exports.X = …` (a property write on
    // some OTHER object — e.g. a webpack/ncc inner module's own exports param,
    // as in next/dist/compiled/p-queue's `e.exports.TimeoutError = TimeoutError`)
    // is NOT mistaken for a named export of the outer bundle. A false positive
    // here makes the wrap emit `export const X = _cjs.X;` at module scope,
    // which shadows the inner binding of the same name during lowering and
    // turns every inner reference to it into `undefined`.
    let dot_re = perry_perex::tooling::Regex::new(
        r"(?:^|[^A-Za-z0-9_$.])(?:module\.)?exports\.([A-Za-z_$][A-Za-z0-9_$]*)\s*=",
    )
    .unwrap();
    // Each pattern below needs a literal that most modules lack; a substring
    // search is far cheaper than the regex scan and skips only sources the
    // pattern cannot match.
    for cap in source
        .contains("exports.")
        .then(|| dot_re.captures_iter(source))
        .into_iter()
        .flatten()
    {
        if let (Some(write), Some(m)) = (cap.get(0), cap.get(1)) {
            if code.holds(write.range()) {
                out(m.as_str(), Some(&source[write.end()..]));
            }
        }
    }

    // Issue #5275: bracket / computed-string-literal named exports —
    // `exports['name'] = …` / `exports["name"] = …` (and the
    // `module.exports['name'] = …` variant). Equivalent to the dot form.
    // The leading boundary class excludes `.` so `e.exports['X'] = …` (an
    // inner webpack/ncc module's own exports param) is not mistaken for a
    // named export of the outer bundle — mirroring the dot matcher above. A
    // genuinely dynamic `exports[k] = …` (non-string-literal key) does not
    // match and stays on the `_cjs` runtime path.
    let bracket_re = perry_perex::tooling::Regex::new(
        r#"(?:^|[^A-Za-z0-9_$.])(?:module\.)?exports\[\s*['"]([A-Za-z_$][A-Za-z0-9_$]*)['"]\s*\]\s*="#,
    )
    .unwrap();
    for cap in source
        .contains("exports[")
        .then(|| bracket_re.captures_iter(source))
        .into_iter()
        .flatten()
    {
        if let (Some(write), Some(m)) = (cap.get(0), cap.get(1)) {
            if code.holds(write.range()) {
                out(m.as_str(), Some(&source[write.end()..]));
            }
        }
    }

    // #10153: Babel emits accessor re-exports with defineProperty rather
    // than an assignment. A descriptor's `get` or `value` may hold a function,
    // but that is not a function declaration in this module. Surface the name
    // through the same value-export path as ordinary exports assignments.
    let descriptor_re = perry_perex::tooling::Regex::new(
        r#"(?:^|[^A-Za-z0-9_$.])(Object\s*\.\s*defineProperty\s*\(\s*(?:module\s*\.\s*)?exports\s*,\s*['"]([A-Za-z_$][A-Za-z0-9_$]*)['"]\s*,)"#,
    )
    .unwrap();
    let has_descriptor = source.contains("defineProperty");
    for cap in has_descriptor
        .then(|| descriptor_re.captures_iter(source))
        .into_iter()
        .flatten()
    {
        let call = cap.get(1).unwrap();
        if code.holds(call.range()) {
            out(cap.get(2).unwrap().as_str(), None);
        }
    }

    // Shape 2: `module.exports = { ... }` — extract every key from the
    // object literal body. Brace-balanced scan because the body may contain
    // nested braces (`module.exports = { fn: function() {} }`). Two key
    // forms are recognized:
    //   - `name` (shorthand: `{ createContext }` ≡ `{ createContext: createContext }`)
    //   - `name: <expr>` (explicit: `{ createContext: createContext }` or `{ name: function() {} }`)
    // String-keyed entries (`"name": …`) and computed-key entries
    // (`[expr]: …`) are intentionally skipped — those don't surface as ESM
    // named exports anyway.
    let bytes = source.as_bytes();
    let mut search_from = 0usize;
    while let Some(idx) = source[search_from..].find("module.exports") {
        let abs = search_from + idx;
        // Skip a `module.exports = { … }` that is in EXPRESSION position rather
        // than at a statement boundary. The dominant case is the
        // `0 && (module.exports = { X: null, Y: null })` idiom that Babel /
        // TypeScript emit as a DEAD type-only export hint (the values are `null`
        // placeholders; the real exports are installed separately, e.g. via
        // `_export(exports, { X: () => X })` getters). Treating the
        // placeholder's keys as named exports overrode the real getter exports
        // with `undefined` (Next.js `built/pages` → `PagesNormalizers`
        // undefined → "undefined is not a constructor").
        //
        // A real top-level assignment is fine even when it's not at column 0
        // (`exports.a = 1; module.exports = { b, c }`) — accept it at a true
        // statement boundary. The dead `0 && (module.exports = …)` hint (and
        // its newline-split form `0 && (\n  module.exports = …\n)`) sits in
        // EXPRESSION position, so the nearest preceding non-whitespace token —
        // searched ACROSS newlines, not just the current line — is `(` (or an
        // operator), never a statement terminator.
        let prefix = &source[..abs];
        let prev_token = prefix.bytes().rev().find(|b| !b.is_ascii_whitespace());
        // Statement terminator / block brace / start-of-file → real statement.
        let stmt_boundary = matches!(prev_token, None | Some(b';') | Some(b'}') | Some(b'{'));
        // Operator / open-bracket / comma → the assignment continues an
        // expression (`0 && (…`, `x =`, `a,`), so it is NOT a real export.
        let expr_continuation = matches!(
            prev_token,
            Some(b'(' | b'&' | b'|' | b',' | b'=' | b'?' | b':' | b'+' | b'-' | b'*' | b'<' | b'>')
        );
        // A clean column-0 / ASI line start is also acceptable (e.g. after a
        // block comment) — but only when the previous token isn't a dangling
        // expression continuation.
        let line_start_ok = prefix
            .bytes()
            .rev()
            .take_while(|&b| b != b'\n')
            .all(|b| b == b' ' || b == b'\t');
        let accept = stmt_boundary || (line_start_ok && !expr_continuation);
        if !accept || !code.holds(abs..abs + "module.exports".len()) {
            search_from = abs + 1;
            continue;
        }
        // Skip past `module.exports`
        let mut p = abs + "module.exports".len();
        // Skip whitespace
        while p < bytes.len() && (bytes[p] == b' ' || bytes[p] == b'\t' || bytes[p] == b'\n') {
            p += 1;
        }
        // Must be `=` (not `.`, `==`, etc.)
        if p >= bytes.len() || bytes[p] != b'=' {
            search_from = abs + 1;
            continue;
        }
        // Reject `==` / `===`
        if p + 1 < bytes.len() && bytes[p + 1] == b'=' {
            search_from = abs + 1;
            continue;
        }
        p += 1;
        // Skip whitespace
        while p < bytes.len() && (bytes[p] == b' ' || bytes[p] == b'\t' || bytes[p] == b'\n') {
            p += 1;
        }
        // Must be `{`
        if p >= bytes.len() || bytes[p] != b'{' {
            search_from = abs + 1;
            continue;
        }
        // Brace-balanced scan to find the matching close.
        let body_start = p + 1;
        let mut depth: i32 = 1;
        let mut q = body_start;
        while q < bytes.len() && depth > 0 {
            match bytes[q] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            q += 1;
        }
        if depth != 0 {
            // Unbalanced — bail out, advance and continue scanning.
            search_from = abs + 1;
            continue;
        }
        let body_end = q - 1; // points at the closing `}`
        let body = &source[body_start..body_end];
        extract_object_literal_entries(body, &mut |name, value| out(name, Some(value)));
        search_from = q;
    }

    // Shape 3: esbuild's generated export table:
    //
    //     __export(src_exports, {
    //       getContext: () => import_get_context.getContext,
    //       refreshToken: () => refreshToken
    //     });
    //
    // The helper definition itself has a non-object second parameter and is
    // therefore not matched. Accept numeric suffixes (`__export2`) used when
    // a bundle has to avoid colliding with an existing binding.
    let esbuild_export_re = perry_perex::tooling::Regex::new(
        r"(?:^|[^A-Za-z0-9_$])__export[0-9]*\s*\(\s*[A-Za-z_$][A-Za-z0-9_$]*\s*,\s*\{",
    )
    .unwrap();
    for export_call in source
        .contains("__export")
        .then(|| esbuild_export_re.find_iter(source))
        .into_iter()
        .flatten()
    {
        let Some(open_rel) = source[export_call.start()..export_call.end()].rfind('{') else {
            continue;
        };
        if !code.holds(export_call.range()) {
            continue;
        }
        let open = export_call.start() + open_rel;
        let mut depth: i32 = 1;
        let mut q = open + 1;
        while q < bytes.len() && depth > 0 {
            match bytes[q] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b'"' | b'\'' => {
                    let quote = bytes[q];
                    q += 1;
                    while q < bytes.len() && bytes[q] != quote {
                        if bytes[q] == b'\\' && q + 1 < bytes.len() {
                            q += 2;
                            continue;
                        }
                        q += 1;
                    }
                }
                b'`' => {
                    q += 1;
                    while q < bytes.len() && bytes[q] != b'`' {
                        if bytes[q] == b'\\' && q + 1 < bytes.len() {
                            q += 2;
                            continue;
                        }
                        q += 1;
                    }
                }
                b'/' if q + 1 < bytes.len() && bytes[q + 1] == b'/' => {
                    q += 2;
                    while q < bytes.len() && bytes[q] != b'\n' {
                        q += 1;
                    }
                    continue;
                }
                b'/' if q + 1 < bytes.len() && bytes[q + 1] == b'*' => {
                    q += 2;
                    while q + 1 < bytes.len() && !(bytes[q] == b'*' && bytes[q + 1] == b'/') {
                        q += 1;
                    }
                    if q + 1 < bytes.len() {
                        q += 2;
                    }
                    continue;
                }
                _ => {}
            }
            q += 1;
        }
        if depth == 0 {
            let body = &source[open + 1..q - 1];
            // Each entry is a getter `() => <expr>`; the export's value is
            // `<expr>`. Any other entry form does not show the value.
            extract_object_literal_entries(body, &mut |name, value| {
                let getter_body = value
                    .trim_start()
                    .strip_prefix("()")
                    .and_then(|rest| rest.trim_start().strip_prefix("=>"));
                out(name, getter_body);
            });
        }
    }
}

/// Extract top-level entries from an object-literal body (the text between
/// `{` and `}`, exclusive). Skips nested braces / brackets / parens so
/// `fn: function() { return 1; }` doesn't pull `return` as a key. Calls
/// `out(key, value)` for each shorthand or `name:` entry at depth 0: the
/// shorthand `{ name }` reports `name` itself as its value, `{ name: <expr> }`
/// reports `<expr>` (up to the next depth-0 `,` or the end of the body).
fn extract_object_literal_entries(body: &str, out: &mut dyn FnMut(&str, &str)) {
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut at_entry_start = true;
    let mut depth: i32 = 0;
    // An explicit `name: <expr>` entry whose value is still being scanned:
    // (key start, key end, value start).
    let mut open_entry: Option<(usize, usize, usize)> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'{' | b'[' | b'(' => {
                depth += 1;
                at_entry_start = false;
                i += 1;
            }
            b'}' | b']' | b')' => {
                depth -= 1;
                i += 1;
            }
            b',' if depth == 0 => {
                if let Some((key_start, key_end, value_start)) = open_entry.take() {
                    out(&body[key_start..key_end], &body[value_start..i]);
                }
                at_entry_start = true;
                i += 1;
            }
            b' ' | b'\t' | b'\n' | b'\r' => {
                i += 1;
            }
            _ if depth == 0 && at_entry_start => {
                // Try to read an identifier at the start of an entry.
                if (b as char).is_ascii_alphabetic() || b == b'_' || b == b'$' {
                    let start = i;
                    while i < bytes.len() {
                        let c = bytes[i];
                        if (c as char).is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let name = &body[start..i];
                    // Skip whitespace after the name.
                    let mut j = i;
                    while j < bytes.len()
                        && (bytes[j] == b' ' || bytes[j] == b'\t' || bytes[j] == b'\n')
                    {
                        j += 1;
                    }
                    // Accept shorthand (`,` / end-of-body) or explicit key (`:`).
                    if j == bytes.len() || bytes[j] == b',' {
                        out(name, name);
                    } else if bytes[j] == b':' {
                        open_entry = Some((start, i, j + 1));
                    }
                    at_entry_start = false;
                } else {
                    // Non-identifier at entry start (e.g. `"key":` string,
                    // `[expr]:` computed, `...spread`) — skip; not an ESM
                    // exportable name.
                    at_entry_start = false;
                    i += 1;
                }
            }
            _ => {
                at_entry_start = false;
                i += 1;
            }
        }
    }
    if let Some((key_start, key_end, value_start)) = open_entry {
        out(&body[key_start..key_end], &body[value_start..]);
    }
}
