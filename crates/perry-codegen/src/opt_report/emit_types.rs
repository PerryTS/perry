//! `--emit-types` (#7685): the positive half of the `--opt-report` stream,
//! written back into each module's source as inline TypeScript annotations.
//!
//! Only a proof becomes an annotation. A binding is annotated when every
//! selected representation recorded for it maps to the same TypeScript type
//! and its declaration is a plain `let`/`const`/`var` identifier with no
//! annotation of its own; anything else is left exactly as written, because a
//! missing annotation costs nothing and a wrong one breaks a downstream `tsc`.

use std::collections::HashMap;

use super::{source_snapshot, Analysis, Entry, Outcome, Position};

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
fn ts_type(e: &Entry) -> Option<&'static str> {
    match (e.analysis, e.rep.as_str()) {
        (Analysis::CanonicalSlot, "I32" | "U32" | "I64") => Some("number"),
        (Analysis::CanonicalSlot, "Str") => Some("string"),
        // Proves only that every observation coerces with ToInt32: the binding
        // may hold `undefined`. Mapping it to `None` also vetoes the canonical
        // I32 selection the same fact licenses for that binding.
        (Analysis::IntValuedTa, _) => None,
        (Analysis::PtrNumArray, _) => Some("number[]"),
        // shortcut: `Ptr<Shape>` entries carry the class only as prose in
        // `detail`, and element-shape loop selections are guarded clones;
        // emitting class and record-shape interfaces needs the shape's field
        // set on the entry itself.
        _ => None,
    }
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
    let mut types: HashMap<u32, (u32, &str, Option<&'static str>)> = HashMap::new();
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
        let ty = ts_type(e);
        let slot = types.entry(id).or_insert((offset, e.name.as_str(), ty));
        // Two analyses disagreeing, or one saying nothing a type can carry,
        // means no single type is proven.
        if slot.2 != ty {
            slot.2 = None;
        }
    }
    let mut inserts: Vec<(usize, &'static str)> = types
        .values()
        .filter_map(|&(offset, name, ty)| Some((annotation_point(source, offset, name)?, ty?)))
        .collect();
    let signatures = entries
        .iter()
        .filter(|e| e.outcome == Outcome::Selected && !e.specialized)
        .filter_map(|e| e.signature.as_ref());
    for sig in signatures {
        for (offset, name, ty) in &sig.params {
            if let (Some(at), Some(ty)) = (param_point(source, *offset, name), ty) {
                inserts.push((at, ty));
            }
        }
        let ret_at = return_point(source, sig.fn_offset);
        if let (Some(at), Some(ty)) = (ret_at, sig.ret) {
            inserts.push((at, ty));
        }
    }
    if inserts.is_empty() {
        return None;
    }
    inserts.sort_unstable();
    inserts.dedup_by_key(|(at, _)| *at);
    let mut annotated = String::with_capacity(source.len() + inserts.len() * 10);
    let mut last = 0;
    for &(at, ty) in &inserts {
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
    next_ok.then_some(end)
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
        }
    }

    fn annotate(source: &str, entries: &[Entry]) -> Option<String> {
        let refs: Vec<&Entry> = entries.iter().collect();
        annotate_module("m.ts", source, &refs).map(|m| m.source)
    }

    #[test]
    fn proven_locals_get_their_type_inline() {
        let src = "function f() { let n = 0; const s = 'a'; let xs = [1, 2]; }";
        let entries = [
            selected("n", 1, Analysis::CanonicalSlot, "I32", src),
            selected("s", 2, Analysis::CanonicalSlot, "Str", src),
            selected("xs", 3, Analysis::PtrNumArray, "Ptr<NumArray>", src),
        ];
        assert_eq!(
            annotate(src, &entries).as_deref(),
            Some("function f() { let n: number = 0; const s: string = 'a'; let xs: number[] = [1, 2]; }")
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
