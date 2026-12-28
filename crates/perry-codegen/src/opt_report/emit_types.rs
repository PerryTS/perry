//! `--emit-types` (#7685): the positive half of the `--opt-report` stream,
//! written back into each module's source as inline TypeScript annotations.
//!
//! Only a proof becomes an annotation. A binding is annotated when every
//! selected representation recorded for it maps to the same TypeScript type
//! and its declaration is a plain `let`/`const`/`var` identifier with no
//! annotation of its own; anything else is left exactly as written, because a
//! missing annotation costs nothing and a wrong one breaks a downstream `tsc`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::{Analysis, Entry, Outcome, Position, source_snapshot};

/// One module's source with the proven annotations inserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotatedModule {
    /// The module name the report uses (project-relative path).
    pub module: String,
    pub source: String,
    pub annotations: usize,
}

/// The TypeScript type a selected representation proves, or `None` when the
/// representation says nothing a TypeScript type can carry soundly.
fn ts_type(e: &Entry) -> Option<Cow<'_, str>> {
    match (e.analysis, e.rep.as_str()) {
        (Analysis::CanonicalSlot, "I32" | "U32" | "I64") => Some("number".into()),
        (Analysis::CanonicalSlot, "Str") => e.ts.as_deref().map(Cow::Borrowed),
        // Proves only that every observation coerces with ToInt32: the binding
        // may hold `undefined`. Mapping it to `None` also vetoes the canonical
        // I32 selection the same fact licenses for that binding.
        (Analysis::IntValuedTa, _) => None,
        (Analysis::PtrNumArray, _) => Some("number[]".into()),
        // Element-shape loop selections are guarded clones and carry no `ts`.
        (Analysis::PtrShape, _) => e.ts.as_deref().map(Cow::Borrowed),
        _ => None,
    }
}

/// An ASCII identifier. Unicode identifiers are valid TypeScript only for
/// some letter classes (`x²` is not), so anything else is quoted or skipped.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// The TypeScript type a `Ptr<Shape>` proof of `class` names: the class itself
/// for a non-generic named class, or the object type of a closed record
/// literal (`{ x: number; label: any }`, `number` only for fields whose every
/// store is proven numeric). `None` for a `{}` builder seed or a family that
/// adds a key after birth, whose declared fields are not the object's keys.
pub(crate) fn shape_ts_type(
    class: &perry_hir::Class,
    numeric_fields: &HashSet<String>,
    family_adds_key: bool,
) -> Option<String> {
    if family_adds_key {
        return None;
    }
    if !class.name.starts_with("__AnonShape_") {
        return (class.type_params.is_empty() && is_identifier(&class.name))
            .then(|| class.name.clone());
    }
    if class.fields.is_empty() {
        return None;
    }
    let mut out = String::from("{ ");
    for field in &class.fields {
        if field.key_expr.is_some()
            || field.is_private
            || field.origin != perry_hir::ClassFieldOrigin::Definition
        {
            return None;
        }
        // A quoted key stays free of `;` so the field count reads back off
        // the type (`record_fields`).
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '-' | ' ' | '.');
        let key = if is_identifier(&field.name) {
            field.name.clone()
        } else if field.name.chars().all(plain) {
            format!("\"{}\"", field.name)
        } else {
            return None;
        };
        let ty = if numeric_fields.contains(&field.name) {
            "number"
        } else {
            "any"
        };
        let _ = write!(out, "{key}: {ty}; ");
    }
    out.push('}');
    Some(out)
}

/// Number of fields in a record type `shape_ts_type` built.
fn record_fields(ty: &str) -> usize {
    ty.matches("; ").count()
}

/// Number of top-level entries of the object literal that initializes the
/// declaration whose identifier ends at `at` (`= { a: 1, b }` is 2). `None`
/// when the initializer is not a literal, holds a spread, or the scan meets a
/// template literal, a `/` or a `<`. HIR folds `const o = {}; o.k = 1` into
/// one literal before lowering, so a shape's fields are the source literal's
/// own keys only when the two counts agree.
fn literal_entries(source: &str, at: usize) -> Option<usize> {
    let rest = source
        .get(at..)?
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let open = source.len() - rest.len();
    if !rest.starts_with('{') {
        return None;
    }
    let (mut depth, mut entries, mut pending) = (0usize, 0usize, false);
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let bytes = source.as_bytes();
    for (i, c) in source[open..].char_indices() {
        // ECMAScript whitespace: Unicode White_Space plus U+FEFF.
        let blank = c.is_whitespace() || c == '\u{FEFF}';
        if depth == 1 && quote.is_none() && !blank && !matches!(c, ',' | '}') {
            pending = true;
        }
        if !c.is_ascii() {
            continue;
        }
        let b = c as u8;
        if let Some(q) = quote {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                _ if b == q => quote = None,
                _ => {}
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'`' | b'/' | b'<' => return None,
            b'.' if depth == 1 && bytes[open + i..].starts_with(b"...") => return None,
            b'(' | b'[' | b'{' => depth += 1,
            b',' if depth == 1 => {
                entries += usize::from(pending);
                pending = false;
            }
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(entries + usize::from(pending));
                }
            }
            _ => {}
        }
    }
    None
}

/// `name` is declared once in `source`, by a `class` statement at the start
/// of a line (optionally `export`ed), and every other whole-word mention is a
/// `new name` or `instanceof name` reference. Any other mention, such as a type
/// parameter, a type alias, an import or a local binding that could shadow the
/// class where the annotation lands, makes the name ineligible.
fn class_in_module_scope(source: &str, name: &str) -> bool {
    let declared = |line: &str| {
        let rest = line.strip_prefix("export ").unwrap_or(line);
        let rest = rest.strip_prefix("default ").unwrap_or(rest);
        rest.strip_prefix("class ")
            .and_then(|r| r.trim_start().strip_prefix(name))
            .is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$'))
    };
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut declarations = 0;
    for (i, _) in source.match_indices(name) {
        let before = &source[..i];
        if before.ends_with(word) || source[i + name.len()..].starts_with(word) {
            continue;
        }
        match before.trim_end().rsplit(|c: char| !word(c)).next() {
            Some("class") => declarations += 1,
            Some("new" | "instanceof") => {}
            _ => return false,
        }
    }
    declarations == 1 && source.lines().any(declared)
}

/// The TypeScript types a typed function's whole-program signature proves:
/// its `$sig` body is the only body, so they hold for every call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TsSignature {
    /// Per parameter: source offset (1-based), name, proven type.
    pub params: Vec<(u32, String, Option<&'static str>)>,
    pub ret: Option<&'static str>,
    /// Source offset (1-based) of the function itself, which anchors the
    /// return type of a function with no parameters.
    pub fn_offset: u32,
}

impl TsSignature {
    pub(crate) fn of(f: &perry_hir::Function, plan: &crate::codegen::SpecFnPlan) -> Option<Self> {
        use crate::codegen::FactsRep;
        let sig = plan.signature.as_ref()?;
        // A record signature is expanded into lanes, which no longer line up
        // with the declared parameters.
        if plan.record.is_some() || sig.params.len() != f.params.len() {
            return None;
        }
        use crate::codegen::FactsElemRep;
        let ts = |rep: &FactsRep| match rep {
            FactsRep::I32 | FactsRep::F64 | FactsRep::I64 => Some("number"),
            // Every Array the value may hold keeps Number elements.
            FactsRep::Arr(arr) => match arr.elem {
                FactsElemRep::F64 | FactsElemRep::I32 => Some("number[]"),
                FactsElemRep::Boxed => None,
            },
            FactsRep::Boxed => None,
        };
        Some(TsSignature {
            params: f
                .params
                .iter()
                .zip(&sig.params)
                .map(|(p, rep)| (p.byte_offset, p.name.clone(), ts(rep)))
                .collect(),
            ret: ts(&sig.ret),
            fn_offset: f.byte_offset,
        })
    }
}

/// Annotate every module whose source the report registered, from `entries`
/// (as drained by [`super::take_entries`]). Modules with no annotation are
/// omitted.
pub fn annotate_sources(entries: &[Entry]) -> Vec<AnnotatedModule> {
    let sources = source_snapshot();
    let mut out: Vec<AnnotatedModule> = sources
        .iter()
        // A CJS-wrapped module's offsets are in wrapped-source coordinates,
        // which would put the annotation into the wrapper's copy of the text.
        .filter(|(_, src)| src.line_offset == 0)
        .filter_map(|(module, src)| {
            let module_entries: Vec<&Entry> =
                entries.iter().filter(|e| &e.module == module).collect();
            annotate_module(module, &src.source, &module_entries)
        })
        .collect();
    out.sort_by(|a, b| a.module.cmp(&b.module));
    out
}

fn annotate_module(module: &str, source: &str, entries: &[&Entry]) -> Option<AnnotatedModule> {
    let mut types: HashMap<u32, (u32, &str, Option<Cow<'_, str>>)> = HashMap::new();
    for e in entries {
        if e.outcome != Outcome::Selected
            || e.position != Position::Local
            // Proven only under a specialized clone's typed parameters.
            || e.specialized
        {
            continue;
        }
        let (Some(id), Some(offset)) = (e.local_id, e.byte_offset) else {
            continue;
        };
        let ty = ts_type(e).filter(|ty| {
            e.analysis != Analysis::PtrShape
                || ty.starts_with('{')
                || class_in_module_scope(source, ty)
        });
        let slot = types
            .entry(id)
            .or_insert((offset, e.name.as_str(), ty.clone()));
        // Two analyses disagreeing, or one saying nothing a type can carry,
        // means no single type is proven.
        if slot.2 != ty {
            slot.2 = None;
        }
    }
    let mut inserts: Vec<(usize, Cow<'_, str>)> = types
        .into_values()
        .filter_map(|(offset, name, ty)| Some((annotation_point(source, offset, name)?, ty?)))
        .filter(|(at, ty)| {
            !ty.starts_with('{') || literal_entries(source, *at) == Some(record_fields(ty))
        })
        .collect();
    let signatures = entries
        .iter()
        .filter(|e| e.outcome == Outcome::Selected && !e.specialized)
        .filter_map(|e| e.signature.as_ref());
    for sig in signatures {
        for (offset, name, ty) in &sig.params {
            if let (Some(at), Some(ty)) = (param_point(source, *offset, name), ty) {
                inserts.push((at, Cow::Borrowed(*ty)));
            }
        }
        let ret_at = return_point(source, sig.fn_offset);
        if let (Some(at), Some(ty)) = (ret_at, sig.ret) {
            inserts.push((at, Cow::Borrowed(ty)));
        }
    }
    if inserts.is_empty() {
        return None;
    }
    inserts.sort_unstable();
    inserts.dedup_by_key(|(at, _)| *at);
    let mut annotated = String::with_capacity(source.len() + inserts.len() * 10);
    let mut last = 0;
    for (at, ty) in &inserts {
        let at = *at;
        annotated.push_str(&source[last..at]);
        annotated.push_str(": ");
        annotated.push_str(ty);
        last = at;
    }
    annotated.push_str(&source[last..]);
    Some(AnnotatedModule {
        module: module.to_string(),
        source: annotated,
        annotations: inserts.len(),
    })
}

/// End of the identifier `name` at 1-based `offset`, when it is a whole
/// identifier there.
fn ident_end(source: &str, offset: u32, name: &str) -> Option<usize> {
    let start = (offset as usize).checked_sub(1)?;
    let end = start.checked_add(name.len())?;
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    (source.get(start..end)? == name && !source[end..].starts_with(is_ident)).then_some(end)
}

/// Byte index just past a parameter identifier written as a plain `name`
/// inside a parenthesized list: preceded by `(` or `,`, followed by `,`, `)`
/// or a default `=`. Patterns, rest elements, optional and annotated
/// parameters, and a bare arrow parameter stay as written.
fn param_point(source: &str, offset: u32, name: &str) -> Option<usize> {
    let end = ident_end(source, offset, name)?;
    let start = end - name.len();
    let before = source[..start].trim_end();
    if !(before.ends_with('(') || before.ends_with(',')) {
        return None;
    }
    let after = source[end..].trim_start();
    let next_ok = after.starts_with(',')
        || after.starts_with(')')
        || (after.starts_with('=') && !after.starts_with("=>") && !after.starts_with("=="));
    next_ok.then_some(end)
}

/// Byte index just past the `)` closing the parameter list of the function
/// declaration `function name(...)` (name optional) at 1-based `offset`, when
/// a body `{` follows it. Function expressions never get here: they lower to
/// closures, which carry no whole-program signature. The scan balances
/// brackets and skips quoted strings; a template literal, a `/` (a regex,
/// comment or division) or a `<` (JSX, whose text may hold a bare `)`, a
/// comparison, or a generic) gives up rather than guess.
fn return_point(source: &str, offset: u32) -> Option<usize> {
    let start = (offset as usize).checked_sub(1)?;
    let rest = source.get(start..)?.strip_prefix("function")?;
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if rest.starts_with(is_ident) {
        return None;
    }
    let rest = rest.trim_start().trim_start_matches(is_ident).trim_start();
    let open = source.len() - rest.len();
    if !rest.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (i, &b) in source.as_bytes()[open..].iter().enumerate() {
        if let Some(q) = quote {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                _ if b == q => quote = None,
                _ => {}
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'`' | b'/' | b'<' => return None,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let close = open + i + 1;
                    return (b == b')' && source[close..].trim_start().starts_with('{'))
                        .then_some(close);
                }
            }
            _ => {}
        }
    }
    None
}

/// Byte index just past the declared identifier, when `offset` (1-based, as in
/// [`Entry::byte_offset`]) names `name` in a `let`/`const`/`var` declarator
/// whose next token is `=` or `;`. Destructuring, `for…of`/`for…in` heads,
/// later declarators of a list, and already-annotated bindings all fail one of
/// those tests and stay as written.
fn annotation_point(source: &str, offset: u32, name: &str) -> Option<usize> {
    let start = (offset as usize).checked_sub(1)?;
    let end = start.checked_add(name.len())?;
    if source.get(start..end)? != name {
        return None;
    }
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if source[end..].starts_with(is_ident) {
        return None;
    }
    let before = source[..start].trim_end();
    let keyword = before.rsplit(|c: char| !is_ident(c)).next()?;
    if !matches!(keyword, "let" | "const" | "var") {
        return None;
    }
    let after = source[end..].trim_start();
    let next_ok = after.starts_with(';')
        || (after.starts_with('=') && !after.starts_with("==") && !after.starts_with("=>"));
    // TypeScript gives a `const` its literal type (`"gen"`, `3`), which a
    // computed key needs; `string` or `number` would only widen it.
    let init = after.strip_prefix('=').unwrap_or("").trim_start();
    let literal_const = keyword == "const"
        && (init.starts_with(['"', '\'', '`', '-', '.'])
            || init.starts_with(|c: char| c.is_ascii_digit())
            || init.starts_with("true")
            || init.starts_with("false"));
    (next_ok && !literal_const).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opt_report::{RegionKind, Tier};

    fn selected(name: &str, id: u32, analysis: Analysis, rep: &str, source: &str) -> Entry {
        Entry {
            module: "m.ts".into(),
            function: "f".into(),
            region: RegionKind::Function,
            position: Position::Local,
            name: name.into(),
            local_id: Some(id),
            analysis,
            outcome: Outcome::Selected,
            rep: rep.into(),
            rule: None,
            reason: None,
            tier: None,
            issue: None,
            loop_depth: 0,
            invoked_per_element: None,
            detail: None,
            byte_offset: Some(source.find(&format!(" {name}")).unwrap() as u32 + 2),
            site: None,
            alloc_context: None,
            alloc_ordinal: None,
            specialized: false,
            signature: None,
            ts: None,
        }
    }

    fn annotate(source: &str, entries: &[Entry]) -> Option<String> {
        let refs: Vec<&Entry> = entries.iter().collect();
        annotate_module("m.ts", source, &refs).map(|m| m.source)
    }

    #[test]
    fn proven_locals_get_their_type_inline() {
        let src = "function f() { let n = 0; let s = 'a'; let xs = [1, 2]; }";
        let entries = [
            selected("n", 1, Analysis::CanonicalSlot, "I32", src),
            Entry {
                ts: Some("string".into()),
                ..selected("s", 2, Analysis::CanonicalSlot, "Str", src)
            },
            selected("xs", 3, Analysis::PtrNumArray, "Ptr<NumArray>", src),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some(
                "function f() { let n: number = 0; let s: string = 'a'; let xs: number[] = [1, 2]; }"
            )
        );
    }

    #[test]
    fn unproven_conflicting_or_unsafe_bindings_stay_as_written() {
        let src = "let a = 1; let b = 2; let c = new P(); let d: number = 3; let e = 1, f = 2; \
                   for (const g of h) {} let k = 1;";
        let mut denied = selected("k", 9, Analysis::CanonicalSlot, "Boxed", src);
        denied.outcome = Outcome::Denied;
        denied.tier = Some(Tier::Fixable);
        let entries = [
            selected("a", 1, Analysis::CanonicalSlot, "I32", src),
            selected("a", 1, Analysis::CanonicalSlot, "Str", src),
            selected("b", 2, Analysis::CanonicalSlot, "I32", src),
            selected("b", 2, Analysis::PtrShape, "Ptr<Shape>", src),
            selected("c", 3, Analysis::PtrShape, "Ptr<Shape>", src),
            selected("d", 4, Analysis::CanonicalSlot, "I32", src),
            selected("f", 6, Analysis::CanonicalSlot, "I32", src),
            selected("g", 7, Analysis::CanonicalSlot, "I32", src),
            denied,
        ];
        assert_eq!(annotate(src, &entries), None);
    }

    /// A typed function's row; each parameter is located by a `context`
    /// string that is unique in `src` and contains its name, and the function
    /// by the last `function` before its first parameter.
    fn signature_row(
        src: &str,
        params: &[(&str, &str, Option<&'static str>)],
        ret: Option<&'static str>,
    ) -> Entry {
        let fn_offset = params.first().map_or(0, |(context, _, _)| {
            src[..src.find(context).unwrap()].rfind("function").unwrap() as u32 + 1
        });
        let mut row = selected("sig", 0, Analysis::SpecAbi, "i32", " sig");
        row.position = Position::Param;
        row.local_id = None;
        row.byte_offset = None;
        row.signature = Some(TsSignature {
            params: params
                .iter()
                .map(|&(context, name, ty)| {
                    let at = src.find(context).unwrap() + context.find(name).unwrap();
                    (at as u32 + 1, name.to_string(), ty)
                })
                .collect(),
            ret,
            fn_offset,
        });
        row
    }

    #[test]
    fn a_typed_signature_annotates_its_parameters_and_return() {
        let src = "function f(a, b = 2) { return a + b; }\nfunction g(x, y) { return x; }";
        let entries = [
            signature_row(
                src,
                &[("(a,", "a", Some("number")), ("b =", "b", Some("number"))],
                Some("number"),
            ),
            signature_row(
                src,
                &[("(x,", "x", Some("number")), ("y)", "y", None)],
                Some("number"),
            ),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some(
                "function f(a: number, b: number = 2): number { return a + b; }\n\
                 function g(x: number, y): number { return x; }"
            )
        );
    }

    #[test]
    fn a_function_without_parameters_gets_its_return_type() {
        let src = "function f() { return 1; }\nexport default function () { return [1]; }\n\
                   function* h() { }\nfunction functionLike() { }";
        let mut f = signature_row(src, &[], Some("number"));
        f.signature.as_mut().unwrap().fn_offset = 1;
        let mut g = signature_row(src, &[], Some("number[]"));
        g.signature.as_mut().unwrap().fn_offset = src.find("function (").unwrap() as u32 + 1;
        let mut h = signature_row(src, &[], Some("number"));
        h.signature.as_mut().unwrap().fn_offset = src.find("function*").unwrap() as u32 + 1;
        let mut like = signature_row(src, &[], Some("number"));
        like.signature.as_mut().unwrap().fn_offset = src.find("functionLike").unwrap() as u32 + 1;
        assert_eq!(
            annotate(src, &[f, g, h, like]).as_deref(),
            Some(
                "function f(): number { return 1; }\nexport default function (): number[] { return [1]; }\n\
                 function* h() { }\nfunction functionLike() { }"
            )
        );
    }

    #[test]
    fn signature_annotations_skip_what_they_cannot_place_safely() {
        let src =
            "function f({a}, ...r) { }\nfunction g(p?: number, q: number) { }\nfunction h(z) { }";
        let mut clone = signature_row(src, &[("(z)", "z", Some("number"))], Some("number"));
        clone.specialized = true;
        let entries = [
            signature_row(
                src,
                &[("{a}", "a", Some("number")), ("...r", "r", Some("number"))],
                None,
            ),
            signature_row(
                src,
                &[("p?", "p", Some("number")), ("q:", "q", Some("number"))],
                None,
            ),
            clone,
        ];
        assert_eq!(annotate(src, &entries), None);
    }

    #[test]
    fn the_return_type_follows_a_parameter_list_of_any_shape() {
        let src = "function f(a = g(1), { b } = { b: [2] }, s = \"x)\") { }\n\
                   function h(t = `)`) { }\nfunction k(d = 1 / 2) { }\n\
                   function m<T>(x: T) { }\nfunction n(y): number { }\n\
                   function j(v = <b>a){c}</b>) { }";
        let row = |context: &str, name: &str| {
            signature_row(src, &[(context, name, None)], Some("number"))
        };
        let entries = [
            row("(a =", "a"),
            row("(t =", "t"),
            row("(d =", "d"),
            row("(x:", "x"),
            row("(y)", "y"),
            row("(v =", "v"),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some(
                "function f(a = g(1), { b } = { b: [2] }, s = \"x)\"): number { }\n\
                 function h(t = `)`) { }\nfunction k(d = 1 / 2) { }\n\
                 function m<T>(x: T) { }\nfunction n(y): number { }\n\
                 function j(v = <b>a){c}</b>) { }"
            )
        );
    }

    #[test]
    fn a_shape_proof_annotates_a_record_or_a_module_scope_class() {
        let src = "class Point { }\nfunction f() {\n  const p = new Point();\n  \
                   const r = { x: 1, s: 'a' };\n  class Local { }\n  const l = new Local();\n  \
                   const q = new Imported();\n  const b = {};\n  const w = { ...o };\n}";
        let shape = |name: &str, id: u32, ts: &str| {
            let mut e = selected(name, id, Analysis::PtrShape, "Ptr<Shape>", src);
            e.ts = Some(ts.to_string());
            e
        };
        let entries = [
            shape("p", 1, "Point"),
            shape("r", 2, "{ x: number; s: any; }"),
            shape("b", 5, "{ k: number; }"),
            shape("w", 6, "{ k: number; }"),
            shape("l", 3, "Local"),
            shape("q", 4, "Imported"),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some(
                "class Point { }\nfunction f() {\n  const p: Point = new Point();\n  \
                 const r: { x: number; s: any; } = { x: 1, s: 'a' };\n  class Local { }\n  \
                 const l = new Local();\n  const q = new Imported();\n  const b = {};\n  \
                 const w = { ...o };\n}"
            )
        );
    }

    #[test]
    fn a_shadowed_class_name_or_a_blank_literal_is_not_annotated() {
        let shape = |src: &str, name: &str, ts: &str| {
            let mut e = selected(name, 1, Analysis::PtrShape, "Ptr<Shape>", src);
            e.ts = Some(ts.to_string());
            e
        };
        let generic = "class Point { }\nfunction f<Point>() {\n  const p = new Point();\n}";
        assert_eq!(annotate(generic, &[shape(generic, "p", "Point")]), None);
        let alias = "class Point { }\ntype Q = Point;\nconst p = new Point();";
        assert_eq!(annotate(alias, &[shape(alias, "p", "Point")]), None);
        for blank in ['\u{a0}', '\u{feff}', '\u{2028}'] {
            let src = format!("function f() {{\n  const b = {{{blank}}};\n}}");
            assert_eq!(annotate(&src, &[shape(&src, "b", "{ k: number; }")]), None);
        }
    }

    /// `source` compiled with the report on, as `--emit-types` writes it.
    fn emitted(source: &'static str) -> String {
        std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let session = crate::opt_report::test_support::Session::start();
                let mut cache = perry_diagnostics::SourceCache::new();
                let parsed =
                    perry_parser::parse_typescript_with_cache(source, "m.js", &mut cache).unwrap();
                let m = perry_hir::lower_module(&parsed.module, "m.js", "m.js").unwrap();
                let opts = crate::CompileOptions {
                    emit_ir_only: true,
                    module_source: Some(source.to_string()),
                    ..Default::default()
                };
                crate::compile_module(&m, opts).unwrap();
                let modules = annotate_sources(&session.entries());
                modules
                    .into_iter()
                    .next()
                    .map_or(source.to_string(), |m| m.source)
            })
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn a_string_typed_value_that_may_hold_anything_is_not_annotated() {
        let out = emitted(
            "function f(o, n) {\n  const a = o.toString();\n  let t = \"x\";\n  \
             t = o.toString();\n  let u = \"y\";\n  u = u + n;\n  return a + t + u;\n}\n\
             console.log(f({ toString() { return 61; } }, 1));\n",
        );
        assert!(out.contains("let u: string"), "{out}");
        assert!(
            !out.contains("a: string") && !out.contains("t: string"),
            "{out}"
        );
    }

    #[test]
    fn a_const_keeps_the_literal_type_typescript_gives_it() {
        let src = "function f(o) { const K = \"gen\"; const n = -1; let s = \"a\"; \
                   const m = o.length; return o[K]; }";
        let entries = [
            Entry {
                ts: Some("string".into()),
                ..selected("K", 1, Analysis::CanonicalSlot, "Str", src)
            },
            selected("n", 2, Analysis::CanonicalSlot, "I32", src),
            Entry {
                ts: Some("string".into()),
                ..selected("s", 3, Analysis::CanonicalSlot, "Str", src)
            },
            selected("m", 4, Analysis::CanonicalSlot, "I32", src),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some(
                "function f(o) { const K = \"gen\"; const n = -1; let s: string = \"a\"; \
                 const m: number = o.length; return o[K]; }"
            )
        );
    }

    #[test]
    fn an_integer_coercion_proof_is_not_a_number_proof() {
        let src = "function f(a) { let x = undefined; x = a[0]; return x | 0; }";
        let entries = [
            selected("x", 1, Analysis::IntValuedTa, "IntValued", src),
            selected("x", 1, Analysis::CanonicalSlot, "I32", src),
        ];
        assert_eq!(annotate(src, &entries), None);
    }

    #[test]
    fn a_shadowing_binding_does_not_clear_the_clone_flag() {
        let _session = crate::opt_report::test_support::Session::start();
        let src = "function f(p) { let n = 0; }";
        let clone_only = selected("n", 1, Analysis::CanonicalSlot, "I32", src);
        let mut shadow = clone_only.clone();
        shadow.local_id = Some(2);
        {
            let _region = crate::opt_report::enter("m.ts", "f", RegionKind::Function);
            crate::opt_report::mark_specialized(true);
            crate::opt_report::push(clone_only);
        }
        let _region = crate::opt_report::enter("m.ts", "f", RegionKind::Function);
        crate::opt_report::push(shadow);
        let entries = crate::opt_report::take_entries();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].specialized);
        assert_eq!(annotate(src, &entries), None);
    }

    #[test]
    fn a_specialized_clone_proves_nothing_for_the_generic_body() {
        let src = "function f(p) { let n = p + 1; }";
        let mut clone_only = selected("n", 1, Analysis::CanonicalSlot, "I32", src);
        clone_only.specialized = true;
        assert_eq!(annotate(src, &[clone_only]), None);
    }

    #[test]
    fn a_local_the_generic_body_also_proves_keeps_its_type() {
        let _session = crate::opt_report::test_support::Session::start();
        let src = "function f(p) { let n = 0; }";
        let entry = selected("n", 1, Analysis::CanonicalSlot, "I32", src);
        {
            let _region = crate::opt_report::enter("m.ts", "f", RegionKind::Function);
            crate::opt_report::mark_specialized(true);
            crate::opt_report::push(entry.clone());
        }
        let _region = crate::opt_report::enter("m.ts", "f", RegionKind::Function);
        crate::opt_report::push(entry.clone());
        let mut clone_only = entry.clone();
        clone_only.name = "only".into();
        crate::opt_report::mark_specialized(true);
        crate::opt_report::push(clone_only);
        let entries = crate::opt_report::take_entries();
        let flags: Vec<(&str, bool)> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.specialized))
            .collect();
        assert_eq!(flags, [("n", false), ("only", true)]);
        assert_eq!(
            annotate(src, &entries[..1]).as_deref(),
            Some("function f(p) { let n: number = 0; }")
        );
    }
}
