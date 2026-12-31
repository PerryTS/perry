//! DynamicImport / ExternFuncRef / I18nString.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use anyhow::Result;
use perry_hir::Expr;
use perry_hir::types::Type as HirType;

use crate::nanbox::double_literal;
use crate::rooting::{Arg, Repr, with_rooted_accumulator, with_rooted_group};
use crate::types::{DOUBLE, I1, I32, I64, PTR};

use super::{
    FnCtx, I18nLowerCtx, emit_string_literal_global, import_origin_suffix,
    is_global_this_builtin_name, lower_expr, nanbox_pointer_inline, nanbox_string_inline,
    unbox_to_i64,
};

#[path = "worker_new.rs"]
mod worker_new;

#[cfg(test)]
#[path = "worker_unresolved_tests.rs"]
mod worker_unresolved_tests;

/// Build the namespace value for a resolved dynamic-import/require target prefix
/// on the current block: a native submodule (`__node_submod__<key>`), a native
/// builtin (`__native_mod__<name>`), or a compiled module (`<prefix>__init` +
/// `@__perry_ns_<prefix>`). Returns a NaN-boxed `DOUBLE` value id.
pub(crate) fn namespace_value_for_prefix(ctx: &mut FnCtx<'_>, prefix: &str) -> String {
    if let Some(key) = prefix.strip_prefix("__node_submod__") {
        let key = key.to_string();
        let submod_label = emit_string_literal_global(ctx, &key);
        let submod_len = key.len();
        let install_sym = crate::nm_install::nm_submod_install_symbol(&key);
        let blk = ctx.block();
        if let Some(s) = install_sym {
            blk.call_void(s, &[]);
        }
        blk.call(
            DOUBLE,
            "js_node_submodule_namespace",
            &[(PTR, &submod_label), (I32, &submod_len.to_string())],
        )
    } else if let Some(name) = prefix.strip_prefix("__native_mod__") {
        let name = name.to_string();
        let mod_label = emit_string_literal_global(ctx, &name);
        let mod_len = name.len();
        let blk = ctx.block();
        if let Some(s) = crate::nm_install::nm_install_symbol(&name) {
            blk.call_void(s, &[]);
        }
        blk.call(
            DOUBLE,
            "js_create_native_module_namespace",
            &[(PTR, &mod_label), (I64, &mod_len.to_string())],
        )
    } else {
        // Issue #753: trigger the target's init (idempotent for Eager targets;
        // the populating call for Deferred targets) before loading its namespace.
        let blk = ctx.block();
        blk.call_void(&format!("{}__init", prefix), &[]);
        blk.load(DOUBLE, &format!("@__perry_ns_{}", prefix))
    }
}

/// A static import's namespace: it exists from linking, so reading it
/// evaluates nothing (`codegen/entry/ns_populate.rs`), unlike `require` and
/// `import()`, which run the target's init.
pub(crate) fn static_namespace_value_for_prefix(ctx: &mut FnCtx<'_>, prefix: &str) -> String {
    if prefix.starts_with("__node_submod__") || prefix.starts_with("__native_mod__") {
        return namespace_value_for_prefix(ctx, prefix);
    }
    let blk = ctx.block();
    blk.call_void(&format!("{prefix}__ns_populate"), &[]);
    blk.load(DOUBLE, &format!("@__perry_ns_{prefix}"))
}

/// A module-owned cached identity, without evaluating its synchronous body.
pub(crate) fn deferred_namespace_value_for_prefix(ctx: &mut FnCtx<'_>, prefix: &str) -> String {
    ctx.block()
        .call(DOUBLE, &format!("{prefix}__deferred_namespace"), &[])
}

/// What `require` returns for a compiled target: its `module.exports` when the
/// namespace carries that alias (CommonJS and JSON targets), else the
/// namespace itself, which is what `require` of an ES module returns.
fn require_value_for_prefix(ctx: &mut FnCtx<'_>, prefix: &str, source: &str) -> String {
    let ns = namespace_value_for_prefix(ctx, prefix);
    if prefix.starts_with("__node_submod__") || prefix.starts_with("__native_mod__") {
        return ns;
    }
    // A known builtin's dynamic-import edge points at its ordinary ESM
    // facade. A synchronous require of the same candidate returns that
    // facade's canonical CommonJS default, not the ESM namespace object.
    let builtin = !perry_hir::is_bare_prefix_only_builtin(source)
        && perry_hir::is_node_builtin_module(source.strip_prefix("node:").unwrap_or(source));
    let key_idx = ctx
        .strings
        .intern(if builtin { "default" } else { "module.exports" });
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let ns_bits = blk.bitcast_double_to_i64(&ns);
    let key_box = blk.load(DOUBLE, &key_handle_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let key_raw = blk.and(I64, &key_bits, crate::nanbox::POINTER_MASK_I64);
    let exports = blk.call(
        DOUBLE,
        "js_object_get_field_by_name_f64",
        &[(I64, &ns_bits), (I64, &key_raw)],
    );
    let exports_bits = blk.bitcast_double_to_i64(&exports);
    let absent = blk.icmp_eq(I64, &exports_bits, crate::nanbox::TAG_UNDEFINED_I64);
    blk.select(I1, &absent, DOUBLE, &ns, &exports)
}

/// Emit the `i1` "the run-time specifier names the candidate `path`". `spec`
/// re-reads the rooted specifier, because the steps before each use can collect.
fn import_names(
    ctx: &mut FnCtx<'_>,
    path: &str,
    spec: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> String {
    let baked = perry_hir::source_remap::baked_path(path);
    let key_idx = ctx.strings.intern(&baked);
    let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    // A file is also named by its `file:` URL, as a string or a `URL` object.
    let named = if std::path::Path::new(path).is_absolute() {
        let mut key = ctx.block().load(DOUBLE, &key_global);
        if perry_hir::source_remap::is_install_relative(&baked) {
            key = ctx
                .block()
                .call(DOUBLE, "js_install_path_literal", &[(DOUBLE, &key)]);
        }
        let spec = spec(ctx);
        ctx.block().call(
            I32,
            "js_module_dynamic_import_names_file",
            &[(DOUBLE, &spec), (DOUBLE, &key)],
        )
    } else {
        let spec = spec(ctx);
        let blk = ctx.block();
        let spec = super::helpers::unbox_str_handle_or_null(blk, &spec);
        let key = blk.load(DOUBLE, &key_global);
        let key = blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, &key)]);
        blk.call(I32, "js_string_equals", &[(I64, &spec), (I64, &key)])
    };
    ctx.block().icmp_ne(I32, &named, "0")
}

/// #5389 Tier 2: lower a synchronous CommonJS `require(expr)` in a compiled
/// external module. Mirrors the dynamic-`import()` dispatch in `lower`, but
/// returns the target **namespace value directly** (no Promise wrap) and uses the
/// ambient createRequire-backed require (`js_module_ambient_require_apply`) as the
/// unresolved / no-match fallthrough instead of a rejected promise — so builtins
/// keep resolving by string and unknown packages throw Node-compatible
/// `MODULE_NOT_FOUND`. `paths` is populated by the same
/// `collect_modules` resolver as `import()`.
fn lower_dynamic_require(ctx: &mut FnCtx<'_>, paths: &[String], arg: &Expr) -> Result<String> {
    // Empty `paths` → genuinely runtime-computed specifier (didn't const-fold).
    // Resolve it entirely through the ambient require.
    if paths.is_empty() {
        let spec_val = lower_expr(ctx, arg)?;
        return Ok(ctx.block().call(
            DOUBLE,
            "js_module_ambient_require_apply",
            &[(DOUBLE, &spec_val)],
        ));
    }

    // Single resolved target: the resolver proved this is the only possible
    // specifier. Evaluate the arg for side effects, then return the namespace
    // directly (or fall back to the ambient require if the driver didn't map the
    // path to a target prefix).
    if paths.len() == 1 {
        let spec_val = lower_expr(ctx, arg)?;
        let target_prefix = ctx.dynamic_import_path_to_prefix.get(&paths[0]).cloned();
        return Ok(match target_prefix {
            Some(prefix) => require_value_for_prefix(ctx, &prefix, &paths[0]),
            None => ctx.block().call(
                DOUBLE,
                "js_module_ambient_require_apply",
                &[(DOUBLE, &spec_val)],
            ),
        });
    }

    // Multi-target: compare the runtime specifier against each resolved path via
    // `js_string_equals`; each match stores its namespace into the result slot.
    // The no-match fallthrough resolves via the ambient require (builtin-or-throw)
    // rather than rejecting.
    let spec_val = lower_expr(ctx, arg)?;
    // #10463: an entry-block slot; in the current block it grew the stack on
    // every loop iteration.
    let result_slot = ctx.func.alloca_entry(DOUBLE);
    let join_block_idx = ctx.new_block("dynamic_require_join");
    let path_handle = super::helpers::unbox_str_handle_or_null(ctx.block(), &spec_val);

    let resolved: Vec<(String, String)> = paths
        .iter()
        .filter_map(|p| {
            ctx.dynamic_import_path_to_prefix
                .get(p)
                .cloned()
                .map(|tgt| (p.clone(), tgt))
        })
        .collect();

    for (i, (path_str, target_prefix)) in resolved.iter().enumerate() {
        let baked = perry_hir::source_remap::baked_path(path_str);
        let key_idx = ctx.strings.intern(&baked);
        let key_entry = ctx.strings.entry(key_idx);
        let key_handle_global = format!("@{}", key_entry.handle_global);

        let blk = ctx.block();
        let mut key_box = blk.load(DOUBLE, &key_handle_global);
        if perry_hir::source_remap::is_install_relative(&baked) {
            key_box = blk.call(DOUBLE, "js_install_path_literal", &[(DOUBLE, &key_box)]);
        }
        let key_handle = blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, &key_box)]);
        let eq_i32 = blk.call(
            I32,
            "js_string_equals",
            &[(I64, &path_handle), (I64, &key_handle)],
        );
        let cond = blk.icmp_ne(I32, &eq_i32, "0");

        let match_block_idx = ctx.new_block(&format!("dyn_require_match_{}", i));
        let next_label = if i + 1 < resolved.len() {
            ctx.new_block(&format!("dyn_require_next_{}", i))
        } else {
            ctx.new_block(&format!("dyn_require_fallback_{}", i))
        };
        let match_label = ctx.block_label(match_block_idx);
        let next_label_str = ctx.block_label(next_label);
        ctx.block().cond_br(&cond, &match_label, &next_label_str);

        ctx.current_block = match_block_idx;
        let join_label = ctx.block_label(join_block_idx);
        let ns_val = require_value_for_prefix(ctx, target_prefix, path_str);
        let blk = ctx.block();
        blk.store(DOUBLE, &ns_val, &result_slot);
        blk.br(&join_label);

        ctx.current_block = next_label;
    }

    // No-match fallthrough: resolve via the ambient require.
    let join_label = ctx.block_label(join_block_idx);
    let fallback = ctx.block().call(
        DOUBLE,
        "js_module_ambient_require_apply",
        &[(DOUBLE, &spec_val)],
    );
    let blk = ctx.block();
    blk.store(DOUBLE, &fallback, &result_slot);
    blk.br(&join_label);

    ctx.current_block = join_block_idx;
    Ok(ctx.block().load(DOUBLE, &result_slot))
}

/// Emit one resolved i18n template (a single locale's translation row) and
/// return the NaN-boxed string result.
///
/// Builds a `(fragment, Option<param_name>)` plan from the template: each
/// `{name}` placeholder splits a fragment; text between/around placeholders
/// is a literal piece. `{{` / `}}` are tolerated as literal braces (matches
/// common i18n conventions and avoids quirks if a translation contains a
/// literal `{`).
///
/// - No placeholders → intern the template and load the static handle.
/// - Otherwise walk the plan and emit a `js_string_concat` chain,
///   accumulating an i64 string handle (NOT a NaN-boxed double — saves the
///   bitcast/mask cycle on every concat):
///     - Lit(s): intern via StringPool, load the handle, mask.
///     - Param(name): look up the pre-lowered value in `lowered_params`,
///       coerce via `js_string_coerce` (which already returns a handle). A
///       placeholder naming an unknown param falls back to the literal
///       `{name}` text so the user can see the bug.
///
/// Params must already be lowered by the caller (exactly once, in source
/// order) — this function only *references* them, so it is safe to call
/// once per locale branch without duplicating side effects.
///
/// The placeholders are coerced in two phases (#11830). `js_string_coerce`
/// allocates and runs a user `toString`, so a later placeholder's coercion can
/// collect while an earlier placeholder's string — or the concatenation built
/// so far — sits in a register. Phase one coerces every placeholder, in order,
/// into its own rooted slot; phase two reads them back and chains the
/// concatenations, which only allocate.
fn emit_i18n_template(
    ctx: &mut FnCtx<'_>,
    template: &str,
    lowered_params: &I18nParams<'_, '_>,
) -> Result<String> {
    #[derive(Debug)]
    enum Part {
        Lit(String),
        Param(String),
    }
    let mut plan: Vec<Part> = Vec::new();
    {
        let bytes = template.as_bytes();
        let mut i = 0usize;
        // Buffer literal fragments as raw bytes and decode once per fragment.
        // Pushing `b as char` would re-encode each byte as its own Unicode
        // scalar, mangling any non-ASCII text in a placeholder-containing
        // template (e.g. `für {name}`). We only ever special-case the ASCII
        // bytes `{`/`}`, so multi-byte UTF-8 sequences stay intact.
        let mut buf: Vec<u8> = Vec::new();
        let flush = |buf: &mut Vec<u8>| String::from_utf8_lossy(&std::mem::take(buf)).into_owned();
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'{' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    buf.push(b'{');
                    i += 2;
                    continue;
                }
                // Find the matching `}`.
                let end = bytes[i + 1..]
                    .iter()
                    .position(|&c| c == b'}')
                    .map(|p| i + 1 + p);
                match end {
                    Some(close) => {
                        if !buf.is_empty() {
                            plan.push(Part::Lit(flush(&mut buf)));
                        }
                        let name = std::str::from_utf8(&bytes[i + 1..close])
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        plan.push(Part::Param(name));
                        i = close + 1;
                    }
                    None => {
                        // Unterminated `{` — treat as literal.
                        buf.push(b);
                        i += 1;
                    }
                }
            } else if b == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                buf.push(b'}');
                i += 2;
            } else {
                buf.push(b);
                i += 1;
            }
        }
        if !buf.is_empty() {
            plan.push(Part::Lit(flush(&mut buf)));
        }
    }

    // Fast path: no `{name}` placeholders → just emit the literal.
    let has_placeholders = plan.iter().any(|p| matches!(p, Part::Param(_)));
    if !has_placeholders {
        let key_idx = ctx.strings.intern(template);
        let handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        return Ok(ctx.block().load(DOUBLE, &handle_global));
    }

    // Phase one: coerce each placeholder into a rooted string handle.
    let mut coerced = crate::rooting::open_rooted_group(0);
    let mut pending = plan.iter().filter(|p| matches!(p, Part::Param(_))).count();
    let mut handles: Vec<Option<crate::rooting::EmittedValue>> = Vec::with_capacity(plan.len());
    for part in &plan {
        handles.push(match part {
            Part::Lit(_) => None,
            Part::Param(name) => {
                let v_box = match lowered_params.read(ctx, name)? {
                    Some(v) => v,
                    None => {
                        let placeholder = format!("{{{}}}", name);
                        let key_idx = ctx.strings.intern(&placeholder);
                        let handle_global =
                            format!("@{}", ctx.strings.entry(key_idx).handle_global);
                        ctx.block().load(DOUBLE, &handle_global)
                    }
                };
                let handle = ctx
                    .block()
                    .call(I64, "js_string_coerce", &[(DOUBLE, &v_box)]);
                pending -= 1;
                Some(coerced.adopt_emitted(ctx, crate::rooting::Repr::Ptr, &handle, pending > 0))
            }
        });
    }
    // Phase two: nothing below collects.
    let mut acc_handle: Option<String> = None;
    for (part, emitted) in plan.iter().zip(handles) {
        let part_handle: String = match (part, emitted) {
            (Part::Param(_), Some(e)) => coerced.reread_emitted(ctx, e),
            (Part::Lit(s), _) => {
                let key_idx = ctx.strings.intern(s);
                let handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                let blk = ctx.block();
                let lit_box = blk.load(DOUBLE, &handle_global);
                unbox_to_i64(blk, &lit_box)
            }
            (Part::Param(_), None) => unreachable!("every placeholder was coerced in phase one"),
        };
        acc_handle = Some(match acc_handle {
            None => part_handle,
            Some(prev) => {
                let blk = ctx.block();
                blk.call(
                    I64,
                    "js_string_concat",
                    &[(I64, &prev), (I64, &part_handle)],
                )
            }
        });
    }
    // `plan` had at least one placeholder so it can't be empty;
    // `acc_handle` is therefore Some. Box the final handle.
    let final_handle = acc_handle.expect("template plan was non-empty");
    let boxed = nanbox_string_inline(ctx.block(), &final_handle);
    coerced.release(ctx);
    Ok(boxed)
}

/// The `{name}` parameters of one `I18nString`, held in a rooted group.
///
/// A parameter is a user expression whose value is read in several blocks of
/// the plural / locale diamond, with `js_string_coerce` (which can collect)
/// between the reads. A register named at lowering time is stale after the
/// first collection, so the values live in the group and every use re-reads
/// its slot here (#11830).
struct I18nParams<'g, 'a> {
    group: &'g crate::rooting::RootedGroup<'a>,
    index: std::collections::HashMap<String, usize>,
}

impl I18nParams<'_, '_> {
    /// Re-read parameter `name` at this point; `None` when the template names
    /// a parameter the call site does not pass.
    fn read(&self, ctx: &mut FnCtx<'_>, name: &str) -> Result<Option<String>> {
        match self.index.get(name) {
            Some(i) => Ok(Some(self.group.reread(ctx, *i)?)),
            None => Ok(None),
        }
    }
}

/// Resolve every locale's template for one i18n string-table row. An empty
/// translation cell means the locale file is missing this key — fall back to
/// `fallback_text` (the base key's source text; for plural-form rows this is
/// the base key WITHOUT the `.one`/`.other` suffix, so an untranslated form
/// never leaks the suffixed registry key to the user).
///
/// Returns `(templates, default_idx, locale_codes)`; a `(vec![fallback],
/// 0, vec![])` triple when i18n isn't configured for this build.
fn resolve_i18n_templates(
    i18n: &Option<I18nLowerCtx>,
    fallback_text: &str,
    string_idx: u32,
) -> (Vec<String>, usize, Vec<String>) {
    let (mut templates, default_idx, locale_codes): (Vec<String>, usize, Vec<String>) =
        match i18n.as_ref() {
            Some(t) if t.key_count > 0 => {
                let locale_count = t.translations.len() / t.key_count;
                let rows = (0..locale_count)
                    .map(
                        |li| match t.translations.get(li * t.key_count + string_idx as usize) {
                            Some(s) if !s.is_empty() => s.clone(),
                            _ => fallback_text.to_string(),
                        },
                    )
                    .collect();
                (rows, t.default_locale_idx, t.locale_codes.clone())
            }
            _ => (Vec::new(), 0, Vec::new()),
        };
    if templates.is_empty() {
        templates.push(fallback_text.to_string());
    }
    let default_idx = default_idx.min(templates.len() - 1);
    (templates, default_idx, locale_codes)
}

/// Emit the runtime locale-row index for this site as an i32 SSA value.
/// `perry_i18n_locale_index_for` lazily detects the system locale on first
/// call (the entry `main` prelude's `perry_i18n_init` normally resolved it
/// already — then this is a cached atomic load), matches it against the
/// configured locale list (one interned "en,de,fr" literal), and returns the
/// row index; an explicit `perry_i18n_set_locale_index` always wins.
fn emit_locale_index(ctx: &mut FnCtx<'_>, locale_codes: &[String], default_idx: usize) -> String {
    let locales_joined = locale_codes.join(",");
    let locales_key_idx = ctx.strings.intern(&locales_joined);
    let locales_handle_global = format!("@{}", ctx.strings.entry(locales_key_idx).handle_global);
    let blk = ctx.block();
    let locales_box = blk.load(DOUBLE, &locales_handle_global);
    let locales_handle = unbox_to_i64(blk, &locales_box);
    blk.call(
        I32,
        "perry_i18n_locale_index_for",
        &[(I64, &locales_handle), (I32, &default_idx.to_string())],
    )
}

/// Emit the value for one resolved i18n row (a `templates` vector in locale
/// order): the compile-time fast path when every locale's template is
/// identical (or the build is single-locale / lacks a runtime locale index),
/// otherwise a branch chain on `locale_idx_val` with the default locale's row
/// as the fallthrough.
fn emit_i18n_row_value(
    ctx: &mut FnCtx<'_>,
    templates: &[String],
    default_idx: usize,
    locale_idx_val: Option<&str>,
    lowered_params: &I18nParams<'_, '_>,
) -> Result<String> {
    let all_same = templates.iter().all(|t| t == &templates[default_idx]);
    let locale_idx = match locale_idx_val {
        Some(v) if !all_same => v,
        _ => return emit_i18n_template(ctx, &templates[default_idx], lowered_params),
    };

    let result_slot = ctx.func.alloca_entry(DOUBLE);
    let join_block_idx = ctx.new_block("i18n_locale_join");

    for (li, template) in templates.iter().enumerate() {
        if li == default_idx {
            continue; // default row is the fallthrough below
        }
        let blk = ctx.block();
        let cond = blk.icmp_eq(I32, locale_idx, &li.to_string());
        let match_block_idx = ctx.new_block(&format!("i18n_locale_{}", li));
        let next_block_idx = ctx.new_block(&format!("i18n_locale_next_{}", li));
        let match_label = ctx.block_label(match_block_idx);
        let next_label = ctx.block_label(next_block_idx);
        ctx.block().cond_br(&cond, &match_label, &next_label);

        ctx.current_block = match_block_idx;
        let val = emit_i18n_template(ctx, template, lowered_params)?;
        let join_label = ctx.block_label(join_block_idx);
        let blk = ctx.block();
        blk.store(DOUBLE, &val, &result_slot);
        blk.br(&join_label);

        ctx.current_block = next_block_idx;
    }

    // Fallthrough: the default locale's row (also covers a stale
    // out-of-range index from perry_i18n_set_locale_index).
    let val = emit_i18n_template(ctx, &templates[default_idx], lowered_params)?;
    let join_label = ctx.block_label(join_block_idx);
    let blk = ctx.block();
    blk.store(DOUBLE, &val, &result_slot);
    blk.br(&join_label);

    ctx.current_block = join_block_idx;
    Ok(ctx.block().load(DOUBLE, &result_slot))
}

/// Materialize a compiled-module namespace through the same runtime constructor
/// used by dynamic import. Namespace locals may also have a default-export
/// prefix for direct-call compatibility, so whole-value reads must take this
/// path before generic imported function/variable lowering.
fn materialize_compiled_namespace(ctx: &mut FnCtx<'_>, name: &str) -> Result<Option<String>> {
    if let Some(prefix) = ctx.namespace_source_prefixes.get(name).cloned() {
        // The module graph owns one namespace and its init guard. Reading a
        // static namespace must load that same object as dynamic import(),
        // rather than rebuilding a projection of its members in the consumer.
        return Ok(Some(if ctx.deferred_namespace_imports.contains(name) {
            deferred_namespace_value_for_prefix(ctx, &prefix)
        } else {
            static_namespace_value_for_prefix(ctx, &prefix)
        }));
    }

    let mut members: Vec<String> = ctx
        .namespace_member_prefixes
        .keys()
        .filter(|(namespace, _)| namespace == name)
        .map(|(_, member)| member.clone())
        .collect();
    if members.is_empty() {
        return Ok(None);
    }
    members.sort();
    members.dedup();
    let count = (members.len() as u32).to_string();
    let zero = "0".to_string();
    let object = ctx
        .block()
        .call(I64, "js_object_alloc", &[(I32, &zero), (I32, &count)]);
    let object = nanbox_pointer_inline(ctx.block(), &object);
    with_rooted_accumulator(
        ctx,
        Repr::Boxed,
        &object,
        true,
        |ctx, accumulator| {
            for member in &members {
                let member_get = Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::ExternFuncRef {
                        name: name.to_string(),
                        param_types: Vec::new(),
                        return_type: HirType::Any,
                    }),
                    property: member.clone(),
                };
                // #10153: materializing `ns` must not snapshot a variable
                // export or invoke a CJS getter. Install a closure that reads
                // the producer's value getter on each subsequent access.
                let is_live = ctx
                    .imported_vars
                    .contains(&crate::namespace_member_var_key(name, member))
                    && !ctx
                        .namespace_member_nested
                        .contains(&(name.to_string(), member.clone()));
                let value = if is_live {
                    let wrapper = crate::codegen::namespace_value_getters::symbol(
                        ctx.strings.module_prefix(),
                        name,
                        member,
                    );
                    ctx.pending_declares.push((
                        wrapper.clone(),
                        DOUBLE,
                        crate::expr::body_call::js_body_param_types(0),
                    ));
                    let info = ctx.block().fn_info_ref(&wrapper);
                    let handle =
                        ctx.block()
                            .call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
                    nanbox_pointer_inline(ctx.block(), &handle)
                } else {
                    lower_expr(ctx, &member_get)?
                };
                let key_index = ctx.strings.intern(member);
                let key_global = format!("@{}", ctx.strings.entry(key_index).handle_global);
                let key = ctx.block().load(DOUBLE, &key_global);
                accumulator.call(
                    ctx,
                    DOUBLE,
                    if is_live {
                        "js_object_define_get_accessor"
                    } else {
                        "js_object_set_property_key"
                    },
                    &[Arg::Plain(DOUBLE, &key), Arg::Plain(DOUBLE, &value)],
                );
            }
            Ok(())
        },
        |ctx, object| {
            // A CommonJS namespace under Bun interop also carries the
            // run-time keys of its evaluated `module.exports`.
            let object = if ctx.cjs_interop_namespaces.contains(name) {
                ctx.block().call(
                    DOUBLE,
                    "js_namespace_adopt_cjs_exports",
                    &[(DOUBLE, object)],
                )
            } else {
                object.to_string()
            };
            Ok(Some(ctx.block().call(
                DOUBLE,
                "js_finalize_namespace",
                &[(DOUBLE, &object)],
            )))
        },
    )
}

/// R3: whether an `import()` site's specifier is a string literal that
/// resolved to a compiled module (not a builtin namespace sentinel), with no
/// options that could select an import-attribute loader. Without a loader
/// hook its value always equals that target's dispatch key.
pub(crate) fn literal_import_of_compiled_module(
    arg: &Expr,
    options: Option<&Expr>,
    resolved: &[(String, String)],
) -> bool {
    let Expr::String(spec) = arg else {
        return false;
    };
    matches!(options, None | Some(Expr::Undefined))
        && matches!(resolved, [(path, prefix)] if path == spec
            && !prefix.starts_with("__native_mod__")
            && !prefix.starts_with("__node_submod__"))
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::WorkerNew {
            paths,
            filename,
            options,
            is_eval,
            ..
        } => worker_new::lower(ctx, paths, filename, options.as_deref(), *is_eval),
        Expr::DynamicImport {
            paths,
            arg,
            options,
            deferred_error,
            synchronous,
            deferred,
            ..
        } => {
            // #5389 Tier 2: a synchronous CommonJS `require(expr)` returns the
            // target namespace value directly (no Promise) and falls back to the
            // ambient createRequire-backed `require` for unresolved / no-match
            // specifiers. Resolution (`paths`) is identical to `import()`.
            if *synchronous {
                return lower_dynamic_require(ctx, paths, arg);
            }
            let hir_options = options.as_deref();
            with_rooted_group(ctx, 3, |ctx, roots| {
                // Both arguments are evaluated once, in order. Keep the specifier
                // live across option evaluation and options live across hooks/init.
                let spec = roots.lower(ctx, arg, true)?;
                let options =
                    roots.lower(ctx, options.as_deref().unwrap_or(&Expr::Undefined), true)?;
                // #5230: a non-resolvable (runtime-computed) specifier was
                // *deferred* (the default, non-strict policy — analog of #5206's
                // eval deferral). Evaluate the arg, then hand the runtime value to
                // the deferred-fallback helper (#6660): a specifier that names a
                // node BUILTIN at runtime (`imp("node:os")` through a helper the
                // resolver couldn't fold) resolves to the builtin namespace like
                // Node; anything else rejects with the descriptive deferral
                // `Error` so `await import(spec)` throws only if this site is
                // actually reached, instead of failing the whole build.
                if let Some(msg) = deferred_error.as_ref().filter(|_| paths.is_empty()) {
                    let msg_val = lower_expr(ctx, &Expr::String(msg.clone()))?;
                    let spec_val = roots.reread(ctx, spec)?;
                    let options_val = roots.reread(ctx, options)?;
                    return Ok(ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_deferred",
                        &[
                            (DOUBLE, &spec_val),
                            (DOUBLE, &options_val),
                            (DOUBLE, &msg_val),
                        ],
                    ));
                }

                // Defensive: an empty `paths` list means the resolver pass
                // failed to populate this node, which `collect_modules`
                // should have raised as a compile error. Fall through to the
                // runtime fallback (#6660: builtin-or-`ERR_MODULE_NOT_FOUND`
                // rejection, never a reasonless `undefined`) rather than crashing the IR.
                if paths.is_empty() {
                    let spec_val = roots.reread(ctx, spec)?;
                    let hooked = ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_apply_hooks",
                        &[(DOUBLE, &spec_val)],
                    );
                    let options_val = roots.reread(ctx, options)?;
                    return Ok(ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_fallback",
                        &[(DOUBLE, &hooked), (DOUBLE, &options_val)],
                    ));
                }

                // Evaluate the runtime path string, apply registered loader hooks,
                // then emit a chain of `import_names` compares. Do this even
                // for a single statically-resolved candidate: TypeScript types are
                // erased at runtime and a hook may rewrite the specifier, so the
                // candidate count does not prove that the runtime value matches.
                // Skipping the compare here used to silently initialize the sole
                // candidate for `load("./other.ts" as any)` and for hook redirects.
                // Each
                // successful compare resolves to its corresponding
                // namespace global. The final fallback emits a rejected
                // promise.
                // #13488: `options.with` is read and validated before any
                // module loads (EvaluateImportCall step 10); a getter's throw
                // or an invalid attribute rejects the call's promise.
                //
                // Result slot: every arm (the rejection here, each match, the
                // fallback) stores its promise and jumps to the join block,
                // which loads it. #10463: in the entry block, like every alloca.
                let result_slot = ctx.func.alloca_entry(DOUBLE);
                let join_block_idx = ctx.new_block("dynamic_import_join");
                let join_label = ctx.block_label(join_block_idx);
                let options_val = roots.reread(ctx, options)?;
                let rejected = ctx.block().call(
                    I64,
                    "js_module_dynamic_import_check_options",
                    &[(DOUBLE, &options_val)],
                );
                let invalid = ctx.block().icmp_ne(I64, &rejected, "0");
                let invalid_idx = ctx.new_block("dynamic_import_invalid_options");
                let valid_idx = ctx.new_block("dynamic_import_valid_options");
                let invalid_label = ctx.block_label(invalid_idx);
                let valid_label = ctx.block_label(valid_idx);
                ctx.block().cond_br(&invalid, &invalid_label, &valid_label);
                ctx.current_block = invalid_idx;
                let blk = ctx.block();
                let boxed = nanbox_pointer_inline(blk, &rejected);
                blk.store(DOUBLE, &boxed, &result_slot);
                blk.br(&join_label);
                ctx.current_block = valid_idx;

                let raw_path_val = roots.reread(ctx, spec)?;
                let path_val = ctx.block().call(
                    DOUBLE,
                    "js_module_dynamic_import_apply_hooks",
                    &[(DOUBLE, &raw_path_val)],
                );
                let path = roots.adopt_emitted(ctx, Repr::Boxed, &path_val, true);

                // Pre-resolve target prefixes so we can skip paths that
                // don't have a known target (driver dropped them).
                let resolved: Vec<(String, String)> = paths
                    .iter()
                    .filter_map(|p| {
                        ctx.dynamic_import_path_to_prefix
                            .get(p)
                            .cloned()
                            .map(|tgt| (p.clone(), tgt))
                    })
                    .collect();

                for (i, (path_str, target_prefix)) in resolved.iter().enumerate() {
                    let cond = import_names(ctx, path_str, |ctx| roots.reread_emitted(ctx, path));

                    let match_block_idx = ctx.new_block(&format!("dyn_import_match_{}", i));
                    let next_label = if i + 1 < resolved.len() {
                        ctx.new_block(&format!("dyn_import_next_{}", i))
                    } else {
                        ctx.new_block(&format!("dyn_import_reject_{}", i))
                    };
                    let match_label = ctx.block_label(match_block_idx);
                    let next_label_str = ctx.block_label(next_label);
                    ctx.block().cond_br(&cond, &match_label, &next_label_str);

                    // Match arm — call target's __init (idempotent), load
                    // namespace, wrap in promise, store into result_slot,
                    // branch to join. Issue #753: the init call is the
                    // only thing that triggers a Deferred target's body
                    // and namespace populator; for Eager targets the
                    // guard short-circuits.
                    ctx.current_block = match_block_idx;
                    let join_label = ctx.block_label(join_block_idx);
                    // #1671: known node-submodule target (sentinel prefix) →
                    // build its namespace via the runtime helper rather than a
                    // compiled-module init + namespace global.
                    let ns_val = if let Some(key) = target_prefix.strip_prefix("__node_submod__") {
                        let key = key.to_string();
                        let submod_label = emit_string_literal_global(ctx, &key);
                        let submod_len = key.len();
                        let install_sym = crate::nm_install::nm_submod_install_symbol(&key);
                        let blk = ctx.block();
                        if let Some(s) = install_sym {
                            blk.call_void(s, &[]);
                        }
                        blk.call(
                            DOUBLE,
                            "js_node_submodule_namespace",
                            &[(PTR, &submod_label), (I32, &submod_len.to_string())],
                        )
                    } else if let Some(name) = target_prefix.strip_prefix("__native_mod__") {
                        // #1673: general native builtin target in a multi-path
                        // (`import(cond ? 'node:crypto' : './local.ts')`) chain.
                        let name = name.to_string();
                        let mod_label = emit_string_literal_global(ctx, &name);
                        let mod_len = name.len();
                        let blk = ctx.block();
                        if let Some(s) = crate::nm_install::nm_install_symbol(&name) {
                            blk.call_void(s, &[]);
                        }
                        if name == "wasi" {
                            blk.call(DOUBLE, "js_wasi_emit_warning", &[]);
                        }
                        blk.call(
                            DOUBLE,
                            "js_create_native_module_namespace",
                            &[(PTR, &mod_label), (I64, &mod_len.to_string())],
                        )
                    } else if *deferred && ctx.program_has_tla {
                        // The record's accessor can collect, so the namespace
                        // is read after it.
                        let accessor = format!("{target_prefix}__async_record");
                        let record = ctx.block().call(I64, &accessor, &[]);
                        let ns = deferred_namespace_value_for_prefix(ctx, target_prefix);
                        let blk = ctx.block();
                        let promise = blk.call(
                            DOUBLE,
                            "js_async_module_import_defer",
                            &[(I64, &record), (DOUBLE, &ns)],
                        );
                        blk.store(DOUBLE, &promise, &result_slot);
                        blk.br(&join_label);
                        ctx.current_block = next_label;
                        continue;
                    } else if *deferred {
                        deferred_namespace_value_for_prefix(ctx, target_prefix)
                    } else if ctx.program_has_tla {
                        let blk = ctx.block();
                        let record =
                            blk.call(I64, &format!("{}__async_record", target_prefix), &[]);
                        let promise = blk.call(DOUBLE, "js_async_module_import", &[(I64, &record)]);
                        blk.store(DOUBLE, &promise, &result_slot);
                        blk.br(&join_label);
                        ctx.current_block = next_label;
                        continue;
                    } else {
                        // A throwing module body rejects the promise instead
                        // of throwing out of `import()`.
                        let init = format!("ptrtoint (ptr @{target_prefix}__init to i64)");
                        // An instruction, not a constant: with workers the
                        // namespace global is thread-local.
                        let namespace = ctx
                            .block()
                            .ptrtoint(&format!("@__perry_ns_{target_prefix}"), I64);
                        let promise = ctx.block().call(
                            DOUBLE,
                            "js_module_dynamic_import_evaluate",
                            &[(I64, &init), (I64, &namespace)],
                        );
                        ctx.block().store(DOUBLE, &promise, &result_slot);
                        ctx.block().br(&join_label);
                        ctx.current_block = next_label;
                        continue;
                    };
                    let blk = ctx.block();
                    let promise = blk.call(I64, "js_promise_resolved", &[(DOUBLE, &ns_val)]);
                    let boxed = nanbox_pointer_inline(blk, &promise);
                    blk.store(DOUBLE, &boxed, &result_slot);
                    blk.br(&join_label);

                    // Move to the next compare block (or fallthrough to
                    // rejection on the last iteration).
                    ctx.current_block = next_label;
                }

                // No-match fallthrough: runtime fallback (#6660) — a builtin
                // specifier resolves like Node, everything else rejects with
                // `ERR_MODULE_NOT_FOUND` (this arm used to reject with literal
                // `undefined`).
                //
                // R3: a string-literal specifier that resolved to a compiled
                // module, with no import attributes, reaches this arm only
                // when a loader hook rewrote it. A program that cannot
                // register one (`program_may_register_loader_hooks`, a
                // whole-program fact) therefore names no builtin here: the
                // arm rejects with `ERR_MODULE_NOT_FOUND` and installs
                // nothing, so the builtin modules are not linked through it.
                let join_label = ctx.block_label(join_block_idx);
                let msg_val = match deferred_error {
                    Some(msg) => Some(lower_expr(ctx, &Expr::String(msg.clone()))?),
                    None => None,
                };
                let path_val = roots.reread_emitted(ctx, path);
                let fallback = if let Some(msg_val) = msg_val {
                    let options_val = roots.reread(ctx, options)?;
                    ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_deferred",
                        &[
                            (DOUBLE, &path_val),
                            (DOUBLE, &options_val),
                            (DOUBLE, &msg_val),
                        ],
                    )
                } else if !ctx.program_may_register_loader_hooks
                    && literal_import_of_compiled_module(arg, hir_options, &resolved)
                {
                    ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_not_found",
                        &[(DOUBLE, &path_val)],
                    )
                } else {
                    let options_val = roots.reread(ctx, options)?;
                    ctx.block().call(
                        DOUBLE,
                        "js_module_dynamic_import_fallback",
                        &[(DOUBLE, &path_val), (DOUBLE, &options_val)],
                    )
                };
                let blk = ctx.block();
                blk.store(DOUBLE, &fallback, &result_slot);
                blk.br(&join_label);

                // Join: load result and return.
                ctx.current_block = join_block_idx;
                Ok(ctx.block().load(DOUBLE, &result_slot))
            })
        }

        // -------- ExternFuncRef as a value --------
        // The Call path in `lower_call.rs` dispatches `Expr::Call { callee:
        // ExternFuncRef, .. } | Expr::RegionCall { callee: // ExternFuncRef, .. }` directly to the cross-module symbol. When
        // an imported function appears as a STANDALONE value — `if
        // (this.ffi.setCursors)` truthiness check, `someFn === otherFn`
        // equality comparison, or being passed as a callback — we route
        // to the source module's canonical `__perry_wrap_perry_fn_*` symbol
        // and ask `js_closure_alloc_singleton` for its shared ClosureHeader.
        // This preserves reference identity across consumers without emitting
        // a second consumer-local wrapper for every imported binding.
        //
        // For namespaces / built-ins that aren't in `import_function_prefixes`
        // (e.g. setTimeout / clearTimeout / Math / Date), we still don't
        // have a wrapper to point at. Fall back to TAG_TRUE so truthiness
        // checks work; calling those values via stored references would
        // need a separate runtime path that this commit doesn't add.
        Expr::ExternFuncRef { name, .. } => {
            // A synthetic deferred require evaluates its dependency at the
            // original call site. Do this before the class/namespace fast
            // paths too: those values can depend on module initialization.
            if name.starts_with("_lazyreq_")
                && let Some(source_prefix) = ctx.import_function_prefixes.get(name)
            {
                let init_fn = format!("{}__init", source_prefix);
                ctx.pending_declares
                    .push((init_fn.clone(), crate::types::VOID, vec![]));
                ctx.block().call_void(&init_fn, &[]);
            }
            // Imported class references (refs #420 / drizzle): when `name`
            // resolves to a class registered in `ctx.class_ids` (populated
            // from `opts.imported_classes` for imported classes too), emit
            // the same constructor function object that local `Expr::ClassRef`
            // produces. This preserves the class's identity and own static
            // symbol properties for imported-class property operations.
            // Class metadata also includes classes that are not lexical
            // imports (for cross-module return-type dispatch). An unrelated
            // class with the same name must not shadow an imported variable.
            if let Some(&cid) = ctx.class_ids.get(name).filter(|_| {
                !ctx.imported_vars.contains(name) && !ctx.namespace_imports.contains(name)
            }) {
                return Ok(super::emit_class_value_cached(ctx, cid));
            }
            // Issue #841: named imports from Node submodules Perry recognizes
            // as runtime-backed values must win over the generic native-module
            // closure wrapper. Default imports use this map too; returning the
            // runtime export here keeps `import consumers from
            // "node:stream/consumers"` equal to the namespace's `.default`
            // object instead of the namespace object itself.
            if let Some((submod_key, exported_name)) = ctx.import_function_node_submodule.get(name)
            {
                if let Some(export) = crate::native_export_value::prepare_submodule(
                    ctx.strings,
                    submod_key,
                    exported_name,
                    false,
                ) {
                    return Ok(export.emit(ctx.block()));
                }
                let install_sym = crate::nm_install::nm_submod_install_symbol(submod_key);
                let submod_label = emit_string_literal_global(ctx, submod_key);
                let name_label = emit_string_literal_global(ctx, exported_name);
                let submod_len = submod_key.len();
                let name_len = exported_name.len();
                let blk = ctx.block();
                if let Some(s) = install_sym {
                    blk.call_void(s, &[]);
                }
                return Ok(blk.call(
                    DOUBLE,
                    "js_node_submodule_export_as_function",
                    &[
                        (PTR, &submod_label),
                        (I32, &submod_len.to_string()),
                        (PTR, &name_label),
                        (I32, &name_len.to_string()),
                    ],
                ));
            }
            if ctx.namespace_imports.contains(name)
                && let Some(namespace) = materialize_compiled_namespace(ctx, name)?
            {
                return Ok(namespace);
            }
            if let Some(source_prefix) = ctx.import_function_prefixes.get(name).cloned() {
                // Issue #678 followup: a V8-fallback import used as a value
                // (rather than called directly) has no native singleton
                // wrapper to point at — the `__perry_wrap_extern_*` for V8
                // imports is the same no-op stub the imported-class branch
                // emits (returns undefined). NaN-box `undefined` so any
                // truthiness check fails closed; equality compares against
                // `undefined`; a call through this value fast-paths through
                // the closure-call's invalid-magic check.
                if ctx.import_function_v8_specifiers.contains_key(name) {
                    return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
                }
                // Issue #678: re-export renames mean the origin's symbol uses
                // the *origin* name as the suffix, not the consumer-visible one.
                let origin_suffix = import_origin_suffix(ctx.import_function_origin_names, name);
                // Imported VARIABLES (exported consts/lets) need to be
                // called through their getter to fetch the value, not
                // wrapped as closures. Without this, `let v = HONE_VERSION`
                // creates a closure wrapper instead of the actual string.
                if ctx.imported_vars.contains(name) {
                    let unmarked = ctx.non_escaping_import.as_ref() == Some(name)
                        && ctx
                            .imported_vars
                            .contains(&crate::imported_append_key(name));
                    let fname = if unmarked {
                        crate::symbol_names::unmarked_getter(&source_prefix, origin_suffix)
                    } else {
                        crate::symbol_names::function(&source_prefix, origin_suffix)
                    };
                    ctx.pending_declares.push((fname.clone(), DOUBLE, vec![]));
                    return Ok(ctx.block().call(DOUBLE, &fname, &[]));
                }
                // Drizzle / cross-module IIFE-pattern static-property fix:
                // route through the SOURCE module's wrapper symbol +
                // `js_closure_alloc_singleton` (same path the source
                // module uses for its own `Expr::FuncRef(id)` value
                // reads) so the consumer gets the same ClosureHeader
                // pointer the source sees. Pre-fix each consumer emitted
                // its own `__perry_extern_closure_<src>__<name>` global
                // with LLVM `internal` linkage, so the consumer-side
                // pointer differed from the source-side singleton. The
                // IIFE pattern `((fn2) => { fn2.X = Y; })(fn)` writes to
                // CLOSURE_DYNAMIC_PROPS keyed by the source-local closure
                // pointer; consumer reads keyed by their own pointer
                // missed every entry. Drizzle hit this on every
                // `sql.raw(...)` / `sql.identifier(...)` / `sql.fromList`
                // call — the `((sql2) => { sql2.raw = ...; })(sql)`
                // pattern in `drizzle-orm/sql/sql.js`. The fix unifies
                // function-declaration imports with the same architecture
                // const-bound closures already use: ONE module-level
                // singleton observed via stable address from every
                // module. `js_closure_alloc_singleton` keys its
                // pool by the body's `JsFunctionInfo`, which only the
                // source module defines (every other module declares it
                // `external`, `crate::fn_info`), so calling it with the
                // source wrapper's info from any module returns the same
                // ClosureHeader the source returned for its
                // `Expr::FuncRef(id)` value-reads. The pre-fix
                // `__perry_extern_closure_<src>__<name>` global is no
                // longer referenced and link-time DCE strips it.
                // Refs #645 deeper followup / #488 drizzle-sqlite.
                let target_name = crate::symbol_names::function(&source_prefix, origin_suffix);
                let wrap_name = format!("__perry_wrap_{}", target_name);
                // Declare the source's wrapper so LLVM accepts the
                // `@<wrap_name>` reference. Signature mirrors the
                // emission in `compile_module`'s wrapper-loop (i64
                // closure_ptr + N doubles, arity capped at 5). The
                // signature is for LLVM-IR well-formedness only — the
                // runtime closure-call machinery casts the func_ptr to
                // its own ABI at dispatch time, so size of the param
                // count here is informational. Defaults to arity 0 if
                // the import metadata didn't carry a count; the runtime
                // path still works because singleton lookup uses the
                // address, not the signature.
                let param_count = ctx
                    .imported_func_param_counts
                    .get(name)
                    .copied()
                    .unwrap_or(0)
                    .min(5);
                let wrap_param_types = crate::expr::body_call::js_body_param_types(param_count);
                ctx.pending_declares
                    .push((wrap_name.clone(), DOUBLE, wrap_param_types));
                let blk = ctx.block();
                let wrap_info = blk.fn_info_ref(&wrap_name);
                let closure_handle =
                    blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &wrap_info)]);
                return Ok(nanbox_pointer_inline(blk, &closure_handle));
            }
            // Issue #841 companion: namespace imports for the same five
            // submodules. The `collect_modules.rs` rejection skips
            // these so the namespace binding flows through HIR and
            // lands here. Emit a call to `js_node_submodule_namespace`
            // which returns a per-submodule stub object whose properties
            // are the function singletons named imports produce.
            if let Some(submod_key) = ctx.namespace_node_submodules.get(name) {
                let submod_label = emit_string_literal_global(ctx, submod_key);
                let submod_len = submod_key.len();
                let install_sym = crate::nm_install::nm_submod_install_symbol(submod_key);
                let blk = ctx.block();
                if let Some(s) = install_sym {
                    blk.call_void(s, &[]);
                }
                return Ok(blk.call(
                    DOUBLE,
                    "js_node_submodule_namespace",
                    &[(PTR, &submod_label), (I32, &submod_len.to_string())],
                ));
            }
            // Issue #629: namespace imports for unresolved modules
            // (`import * as fsp from "node:fs/promises"`) — when the
            // module isn't backed by perry-stdlib bindings or compiled
            // sources, the binding lands here. Pre-fix the catch-all
            // returned TAG_TRUE so `typeof fsp === "boolean"` and every
            // property access produced the confusing "(boolean).X is
            // not a function" error. Route to the runtime stub which
            // returns an empty-object pointer (typeof "object", every
            // property reads undefined). Namespace bindings registered
            // in `ctx.namespace_imports` already short-circuit via
            // dedicated arms above; this catch-all only fires for
            // names with no resolution at all.
            if ctx.namespace_imports.contains(name) {
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_unresolved_namespace_stub", &[]));
            }
            // #4950: built-in globals that HIR lowers to `ExternFuncRef` even in VALUE position (the
            // `is_builtin_function` timer set — `setTimeout`, `setImmediate`, …) must not fall through
            // to the TAG_TRUE sentinel: `var localSetImmediate = setImmediate` has to be callable
            // (scheduler's host-callback setup, → react-reconciler → every React renderer). Resolve
            // them to the same `populate_global_this_builtins` closure `globalThis.<name>`
            // reads, which is callable through the dynamic dispatch path.
            if is_global_this_builtin_name(name) {
                crate::expr::property_get::globalget::emit_global_value_installs(ctx, name);
                return crate::expr::property_get::globalget::lower_global_builtin_read(ctx, name);
            }
            // A default-import alias of a Node builtin module used as a VALUE
            // (`const nodeTimers = require('node:timers')`, adopted to an
            // import by the CJS wrap) — materialize the real native-module
            // namespace object so member reads, monkey-patch writes, and
            // enumeration behave: `typeof nodeTimers` must not be "boolean" (Next.js's
            // fast-set-immediate extension writes `nodeTimers.setImmediate = patched` at startup).
            if let Some(source) = ctx.imported_class_sources.get(name) {
                let bare = source.strip_prefix("node:").unwrap_or(source).to_string();
                if perry_hir::is_node_builtin_module(&bare) {
                    let module_label = emit_string_literal_global(ctx, &bare);
                    let module_len = bare.len();
                    let blk = ctx.block();
                    if let Some(s) = crate::nm_install::nm_install_symbol(&bare) {
                        blk.call_void(s, &[]);
                    }
                    return Ok(blk.call(
                        DOUBLE,
                        "js_create_native_module_namespace",
                        &[(PTR, &module_label), (I64, &module_len.to_string())],
                    ));
                }
            }
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_TRUE)))
        }

        // -------- I18nString — compile-time resolution + runtime interpolation --------
        // Two cases:
        //
        //  (a) `ctx.i18n` is `None` — the project doesn't configure i18n,
        //      or this build doesn't have a snapshot threaded through.
        //      Fall back to emitting the verbatim key string. Lower
        //      params for side effects (closure collection, string
        //      literal interning) so they don't get dropped.
        //
        //  (b) `ctx.i18n` is `Some(I18nLowerCtx { translations,
        //      key_count, default_locale_idx })` — pull the right cell
        //      from the flat 2D table at compile time using the entry's
        //      `string_idx`, then:
        //
        //      - If the resolved string has no `{name}` placeholders,
        //        intern it as a string literal and load the handle.
        //      - Otherwise, parse the placeholders, lower each param's
        //        value, `js_string_coerce` to a handle, and chain
        //        `js_string_concat` calls to build the final string at
        //        runtime. Fragments are interned via the StringPool so
        //        identical templates share storage.
        //
        // Plurals: when the key carries `.zero`/`.one`/…/`.other` variants
        // in the locale files (registered by the perry-transform pass as
        // `plural_forms: (category, string_idx)` rows) AND the call site
        // passes the detected plural parameter, the lowering selects the
        // CLDR plural category at runtime via `perry_i18n_plural_category`
        // and branches to the matching form's row — each form then runs the
        // same per-locale selection as a non-plural key. Sites without a
        // count param (or keys without plural variants) use the canonical
        // `string_idx` row directly.
        Expr::I18nString {
            key,
            string_idx,
            params,
            plural_forms,
            plural_param,
        } => lower_i18n_string(ctx, key, *string_idx, params, plural_forms, plural_param),

        // -------- Child Process --------
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

/// Lower an `I18nString`: resolve the table row at compile time, root the
/// call site's params, and emit the per-locale / per-plural-form diamond.
fn lower_i18n_string(
    ctx: &mut FnCtx<'_>,
    key: &str,
    string_idx: u32,
    params: &[(String, Box<Expr>)],
    plural_forms: &[(u8, u32)],
    plural_param: &Option<String>,
) -> Result<String> {
    // Resolve every locale's template for the base row (and later,
    // each plural form's row) from the flat 2D table.
    let (templates, default_idx, locale_codes) = resolve_i18n_templates(ctx.i18n, key, string_idx);

    // Lower each param exactly once, up front, so closures and
    // side effects in arg expressions fire in source order — no
    // matter which locale/plural branch runs (or whether the
    // template references the param at all). The values are rooted in one
    // group that spans the whole diamond and is read back at each use
    // (#11830); the template's own coercions are the window every param
    // is live across, so each one is rooted.
    crate::rooting::with_rooted_group(ctx, params.len(), |ctx, group| {
        let mut index = std::collections::HashMap::with_capacity(params.len());
        for (name, v) in params {
            index.insert(name.clone(), group.lower(ctx, v, true)?);
        }
        let lowered_params = I18nParams {
            group: &*group,
            index,
        };
        lower_i18n_rows(
            ctx,
            key,
            string_idx,
            plural_forms,
            plural_param,
            I18nRows {
                templates: &templates,
                default_idx,
                locale_codes: &locale_codes,
            },
            &lowered_params,
        )
    })
}

/// The rows of the translation table.
#[derive(Clone, Copy)]
pub(crate) struct I18nRows<'a> {
    pub(crate) templates: &'a [String],
    pub(crate) default_idx: usize,
    pub(crate) locale_codes: &'a [String],
}

fn lower_i18n_rows(
    ctx: &mut FnCtx<'_>,
    key: &str,
    string_idx: u32,
    plural_forms: &[(u8, u32)],
    plural_param: &Option<String>,
    I18nRows {
        templates,
        default_idx,
        locale_codes,
    }: I18nRows<'_>,
    lowered_params: &I18nParams<'_, '_>,
) -> Result<String> {
    // A runtime locale index is only meaningful when the table
    // metadata is consistent and there is more than one locale.
    let multi_locale = locale_codes.len() == templates.len() && templates.len() > 1;

    // Plural selection applies when the key has plural variants and
    // this site actually passes the plural parameter.
    let count_idx = plural_param
        .as_ref()
        .and_then(|p| lowered_params.index.get(p))
        .copied()
        .filter(|_| !plural_forms.is_empty());

    let Some(count_idx) = count_idx else {
        // Non-plural path: base row only.
        let locale_idx = if multi_locale {
            Some(emit_locale_index(ctx, locale_codes, default_idx))
        } else {
            None
        };
        return emit_i18n_row_value(
            ctx,
            templates,
            default_idx,
            locale_idx.as_deref(),
            lowered_params,
        );
    };

    // Plural path. The locale index feeds both the CLDR category
    // lookup and each form's per-locale template selection.
    let locale_idx = if multi_locale {
        emit_locale_index(ctx, locale_codes, default_idx)
    } else {
        // Single-locale build: row 0 is the only (= default) row.
        default_idx.to_string()
    };
    // Re-read the count at the call, below the locale-index step.
    let count_val = lowered_params.group.reread(ctx, count_idx)?;
    let category = ctx.block().call(
        I32,
        "perry_i18n_plural_category",
        &[(I32, &locale_idx), (DOUBLE, &count_val)],
    );

    // `other` (category 5) is the fallthrough when present; a key
    // with no `.other` variant falls back to the base row.
    let fallback_row: u32 = plural_forms
        .iter()
        .find(|(cat, _)| *cat == 5)
        .map(|(_, idx)| *idx)
        .unwrap_or(string_idx);

    let result_slot = ctx.func.alloca_entry(DOUBLE);
    let join_block_idx = ctx.new_block("i18n_plural_join");

    for (cat, form_idx) in plural_forms.iter().filter(|(cat, _)| *cat != 5) {
        let blk = ctx.block();
        let cond = blk.icmp_eq(I32, &category, &cat.to_string());
        let match_block_idx = ctx.new_block(&format!("i18n_plural_{}", cat));
        let next_block_idx = ctx.new_block(&format!("i18n_plural_next_{}", cat));
        let match_label = ctx.block_label(match_block_idx);
        let next_label = ctx.block_label(next_block_idx);
        ctx.block().cond_br(&cond, &match_label, &next_label);

        ctx.current_block = match_block_idx;
        let (form_templates, form_default_idx, _) =
            resolve_i18n_templates(ctx.i18n, key, *form_idx);
        let locale_idx_ref = multi_locale.then_some(locale_idx.as_str());
        let val = emit_i18n_row_value(
            ctx,
            &form_templates,
            form_default_idx,
            locale_idx_ref,
            lowered_params,
        )?;
        let join_label = ctx.block_label(join_block_idx);
        let blk = ctx.block();
        blk.store(DOUBLE, &val, &result_slot);
        blk.br(&join_label);

        ctx.current_block = next_block_idx;
    }

    // Fallthrough: the `other` form (or the base row).
    let (fb_templates, fb_default_idx, _) = resolve_i18n_templates(ctx.i18n, key, fallback_row);
    let locale_idx_ref = multi_locale.then_some(locale_idx.as_str());
    let val = emit_i18n_row_value(
        ctx,
        &fb_templates,
        fb_default_idx,
        locale_idx_ref,
        lowered_params,
    )?;
    let join_label = ctx.block_label(join_block_idx);
    let blk = ctx.block();
    blk.store(DOUBLE, &val, &result_slot);
    blk.br(&join_label);

    ctx.current_block = join_block_idx;
    Ok(ctx.block().load(DOUBLE, &result_slot))
}

#[cfg(test)]
#[path = "dynamic_import_literal_tests.rs"]
mod dynamic_import_literal_tests;
