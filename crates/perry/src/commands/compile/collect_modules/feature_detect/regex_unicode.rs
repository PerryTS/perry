//! Retain Unicode property membership wherever a pattern that may need it
//! can reach the RegExp compiler. `docs/src/internals/regex-unicode-selection.md`
//! carries the proof.
use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, Module};

fn pattern_needs_properties(pattern: &str, flags: &str) -> bool {
    flags.contains(['u', 'v'])
        || !pattern.is_ascii()
        || pattern.contains("(?<")
        || pattern.contains(r"\u")
        || pattern.contains(r"\p")
        || pattern.contains(r"\P")
}

/// Members whose value compiles a caller's pattern or flags, and the
/// namespaces whose aliases bypass the dedicated reflective lowerings.
fn producer_key(key: &str) -> bool {
    matches!(
        key,
        "RegExp"
            | "constructor"
            | "compile"
            | "URLPattern"
            | "Function"
            | "Object"
            | "Reflect"
            | "search"
            | "match"
            | "matchAll"
    )
}

/// RegExp.prototype's protocol methods take source and flags from their
/// receiver, so their value turns any object into a pattern producer.
fn protocol_symbol(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::WellKnownSymbol("split" | "matchAll" | "match" | "replace" | "search")
    )
}

/// A member key that may name a producer at run time.
fn open_key(key: &Expr) -> bool {
    match key {
        Expr::String(key) => producer_key(key),
        Expr::Number(_) | Expr::Integer(_) => false,
        Expr::WellKnownSymbol(_) => protocol_symbol(key),
        _ => true,
    }
}

fn coercion_needs_properties(module: &Module, pattern: &Expr) -> bool {
    let conversion_key = |key: &str| matches!(key, "toString" | "valueOf" | "__proto__");
    match pattern {
        Expr::String(pattern) => pattern_needs_properties(pattern, ""),
        // A RegExp argument is used as is, never recompiled from a string.
        Expr::RegExp { pattern, flags } => pattern_needs_properties(pattern, flags),
        Expr::Number(_) | Expr::Integer(_) | Expr::Bool(_) | Expr::Null | Expr::Undefined => false,
        // A fresh ordinary object's default conversion is "[object Object]".
        // Field values do not participate. Spreads and computed keys cannot
        // use this proof.
        Expr::Object(fields) => fields.iter().any(|(key, _)| conversion_key(key)),
        Expr::New { class_name, .. } => !module.classes.iter().any(|class| {
            class.name == *class_name
                && class.is_literal_shape()
                && class.computed_members.is_empty()
                && class
                    .fields
                    .iter()
                    .all(|field| !conversion_key(&field.name))
        }),
        _ => true,
    }
}

/// A Proxy target that can be neither a RegExp nor inherit from one. An
/// instance of a declared class is one: a class with a RegExp ancestor is
/// selected where it is declared.
fn fresh_non_regex(module: &Module, expr: &Expr) -> bool {
    match expr {
        Expr::Closure { .. }
        | Expr::FuncRef(_)
        | Expr::Object(_)
        | Expr::ObjectSpread { .. }
        | Expr::Array(..) => true,
        Expr::New { class_name, .. } => module.classes.iter().any(|c| c.name == *class_name),
        _ => false,
    }
}

fn expression(module: &Module, expr: &Expr) -> bool {
    match expr {
        Expr::RegExp { pattern, flags } => return pattern_needs_properties(pattern, flags),
        // The walker does not enter function bodies.
        Expr::Closure { body, .. }
            if super::stmts_any_expr(body, &mut |e| expression(module, e)) =>
        {
            return true
        }
        Expr::StringMatch { string, regex } | Expr::StringMatchAll { string, regex } => {
            return coercion_needs_properties(module, regex)
                || expression(module, string)
                || expression(module, regex);
        }
        // A glob's POSIX classes (`[[:alpha:]]`) compile to Unicode property classes.
        Expr::PathMatchesGlob(..)
        | Expr::PathWin32 {
            method: perry_hir::PathWin32Method::MatchesGlob,
            ..
        } => return true,
        // A literal key naming a producer or a protocol method.
        Expr::IndexGet { index, .. }
        | Expr::ReflectGet { key: index, .. }
        | Expr::ReflectGetOwnPropertyDescriptor { key: index, .. }
        | Expr::ObjectGetOwnPropertyDescriptor(_, index)
            if matches!(index.as_ref(), Expr::String(_) | Expr::WellKnownSymbol(_))
                && open_key(index) =>
        {
            return true
        }
        // A call through a key that may name a producer. A producer read
        // through a run-time key and called through another binding is not
        // tracked: Perex panics when its pattern needs the absent membership.
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::NewDynamic { callee, .. }
        | Expr::NewDynamicSpread { callee, .. }
            if matches!(callee.as_ref(), Expr::IndexGet { index, .. }
                | Expr::ReflectGet { key: index, .. } if open_key(index)) =>
        {
            return true
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if matches!(property.as_str(), "search" | "match" | "matchAll") {
                    return args
                        .first()
                        .is_some_and(|pattern| coercion_needs_properties(module, pattern))
                        || expression(module, object)
                        || args.iter().any(|e| expression(module, e));
                }
            }
        }
        Expr::PropertyGet { property, .. } if producer_key(property) => return true,
        // A RegExp's flags, source and constructor are read by protocol
        // methods through ordinary property access: an object that inherits
        // from a RegExp, or redefines those members, supplies both.
        Expr::PropertySet { property: key, .. } if key == "__proto__" => return true,
        Expr::PutValueSet { key, .. } | Expr::IndexSet { index: key, .. } if matches!(key.as_ref(), Expr::String(key) if key == "__proto__") => {
            return true
        }
        Expr::ExternFuncRef { name, .. } if name == "js_object_literal_set_prototype" => {
            return true
        }
        Expr::ProxyNew { target, .. } if !fresh_non_regex(module, target) => return true,
        Expr::ObjectGetPrototypeOf(_)
        | Expr::ReflectGetPrototypeOf(_)
        | Expr::ObjectSetPrototypeOf(_, _)
        | Expr::ReflectSetPrototypeOf { .. }
        | Expr::ObjectDefineProperty(_, _, _)
        | Expr::ObjectDefineProperties(_, _)
        | Expr::ReflectDefineProperty { .. }
        | Expr::ReflectSet { .. }
        | Expr::ObjectCreate(_, _)
        | Expr::ReflectApply { .. }
        | Expr::ReflectConstruct { .. }
        | Expr::RegExpDynamic { .. } => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found |= expression(module, child));
    found
}

pub(super) fn needed(module: &Module) -> bool {
    // A RegExp subclass constructs from its arguments without a
    // RegExpDynamic site. Any other parent is a user class (checked where it
    // is declared) or a builtin that never compiles a pattern.
    let regexp = |name: &str| name == "RegExp" || name.ends_with(".RegExp");
    module.classes.iter().any(|class| {
        class.extends_name.as_deref().is_some_and(regexp)
            || class
                .native_extends
                .as_ref()
                .is_some_and(|(_, name)| regexp(name))
    }) || super::global_object::may_escape(module)
        || super::module_any_expr(module, &mut |e| {
            let needed = expression(module, e);
            if needed {
                log::debug!("regex Unicode producer in {}: {e:?}", module.name);
            }
            needed
        })
}

#[cfg(test)]
mod tests {
    use super::super::tests::detect_for_source;

    #[test]
    fn regex_unicode_selection_covers_static_and_dynamic_producers() {
        for source in [
            r"/\p{L}/u.test('é');",
            r"/[[a-z]--[q]]/v.test('a');",
            r"import * as path from 'node:path'; path.matchesGlob('a', process.argv[2]);",
            r"import * as path from 'node:path'; path.win32.matchesGlob('a', process.argv[2]);",
            r"/(?<α>a)/.test('a');",
            r"/(?<α>a)/.test('a');",
            r"/k/iu.test('K');",
            r"new RegExp(process.argv[2], 'u');",
            r"RegExp(process.argv[2]);",
            r"const r = /a/; function f(k: number) { return r[k]('\\p{L}', 'u'); } f('compile' as any);",
            r"class R extends RegExp {} new R(process.argv[2], 'u');",
            r"const C = RegExp; class R extends C {} new R(process.argv[2], 'u');",
            r"class R extends globalThis.RegExp {} new R(process.argv[2], 'u');",
            r"function base(): any { return /a/.constructor; } class R extends base() {} new R(process.argv[2], 'u');",
            r"const C = RegExp; new C(process.argv[2], 'u');",
            r"const r = /a/; r.compile(process.argv[2], 'u');",
            r"const r = /a/; r[process.argv[2]]('\\p{L}', 'u');",
            r"const r = /a/; r['compile']('\\p{L}', 'u');",
            r"const r = /a/; new r.constructor('\\p{L}', 'u');",
            r"'a'.match(process.argv[2]);",
            r"'a'.matchAll(process.argv[2]);",
            r"'a'.search({ toString() { return process.argv[2]; } });",
            r"const m = ''.match; m.call('a', process.argv[2]);",
            r"const g = globalThis; new g[process.argv[2]]('\\p{L}', 'u');",
            r"class C { static r = /\p{L}/u; f() { return /(?<α>a)/; } }",
            r"function f(r = /\p{L}/u) { return r; }",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    #[test]
    fn regex_unicode_selection_enters_closure_bodies() {
        for source in [
            r"const f = () => new RegExp(process.argv[2]); f();",
            r"console.log(['é'].map(s => /\p{L}/u.test(s)));",
            r"function outer() { return () => 'a'.match(process.argv[2]); } outer()();",
            r"const o = { m() { return /(?<α>a)/.exec('a'); } }; o.m();",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    /// The protocol methods read source, flags and constructor through
    /// ordinary property access, so each way to supply them retains the
    /// tables even for an ASCII literal.
    #[test]
    fn regex_unicode_selection_covers_protocol_receivers() {
        for source in [
            r"const p = new Proxy(/a/, { get(t: any, k: any) { return k === 'source' ? '\\p{L}' : t[k]; } }); 'x'.split(p as any);",
            r"const o = { __proto__: /a/, source: '\\p{L}', flags: 'u' }; 'x'.split(o as any);",
            r"const o: any = { source: '\\p{L}', flags: 'u' }; o.__proto__ = /a/; 'x'.split(o);",
            r"const o: any = { source: '\\p{L}', flags: 'u' }; o['__proto__'] = /a/; 'x'.split(o);",
            r"const o = { [Symbol.match]: true, source: '\\p{L}', flags: 'u', [Symbol.split]: /a/[Symbol.split] }; 'x'.split(o as any);",
            r"const o = Object.create(/a/, { source: { value: '\\p{L}' }, flags: { value: 'u' } }); 'x'.split(o);",
            r"const r = /a/; Object.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const O = Object; const r = /a/; O.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const R = Reflect; const r = /a/; R.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const r = /a/; Object.setPrototypeOf(r, { flags: 'u' }); 'x'.split(r);",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn regex_unicode_selection_omits_closed_ascii_literals() {
        for source in [
            r"'a b'.split(/\s+/);",
            r"/^[a-z]+$/i.test('hello');",
            r"const word = /^[a-z]+$/i; console.log(word.test('hello'), 'a1'.replace(word, ''));",
            r"function expose() { return /a/; } console.log(expose().test('a'));",
            r"const list = [/a/]; console.log(list[0].source);",
            r"console.log('abc'.match(/b/), [...'abab'.matchAll(/b/g)].length, 'abc'.search(/c/));",
            r"class C { search() { return 1; } } const c = new C(); c.search();",
            r"class C { x = 1; search(options) { return options.maxNodes; } } const c = new C(); c.search({level: 10, maxNodes: Number(process.argv[2])});",
            r"const a = [1, 2]; console.log(a[1]);",
            r"function f(values: any, key: any) { return values[key]; } console.log(f([1, 2], 1)); 'a b'.split(/\s+/);",
            r"class C { table = new Map<string, number>(); parse(fen: string) { return fen.trim().split(/\s+/); } } new C().parse('a b');",
            r"console.log('hello');",
        ] {
            assert!(!detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    /// Function values, method calls, user consumers and proxies cannot
    /// compile a pattern without one of the producers above.
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn regex_unicode_selection_omits_function_values_and_user_consumers() {
        for source in [
            r"const trim = (s: string) => s.trim(); console.log([' a '].map(trim));",
            r"function helper() { return 1; } const g = () => helper(); console.log(g());",
            r"function fmt(this: any, s: string) { return this.p + s; } console.log(fmt.call({ p: '>' }, 'x'), fmt.apply({ p: '<' }, ['y']), fmt.bind({ p: '=' })('z'));",
            r"console.log(String.prototype.split.call('a-b', '-'));",
            r"const o = { split(r: any) { return r; } }; console.log(o.split(/a/).source);",
            r"class C { split(r: any) { return r; } test() { return 1; } exec() { return 2; } } console.log(new C().split(/a/).source);",
            r"const o: any = {}; o[process.argv[2]] = (r: any) => r; console.log(o.split(/a/));",
            r"const custom = { [Symbol.split](v: any) { return v; } }; console.log('ab'.split(custom as any));",
            r"const p = new Proxy(function () {}, { apply(_t: any, _s: any, a: any[]) { return a[0]; } }); console.log(p(1));",
            r"const p = new Proxy({ a: 1 }, { get(t: any, k: any) { return t[k]; } }); console.log(p.a);",
            r"class E extends Error {} console.log(new E('x').message);",
            r"class C { *[Symbol.iterator]() { yield 1; } } console.log([...new C()]);",
            r"const handlers: any = { a: () => 1 }; console.log(handlers['a'](), Object.assign({}, { b: 2 }));",
            r"const fns = [(x: number) => x]; console.log(fns[0](1));",
        ] {
            assert!(!detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }
}
