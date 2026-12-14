//! Rule ONCE ("at most once"): a call guarded by a closure-local flag that
//! is switched off before the call is entered runs at most once (bundler
//! module wrappers: bun `__commonJS`/`__esm`, rolldown `__commonJSMin`/
//! `__esmMin`, rollup `requireX`/`hasRequiredX`). A class evaluated at loop
//! depth 0 of such a body is evaluated once: its template is not per
//! evaluation, so its constructor fields are definite. Where the proof fails
//! nothing changes (the template stays per evaluation, fields reserved).

use super::*;

const BUN: &str =
    "var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);\n";

const FOO: &str =
    "class Foo { a: number; b: number; constructor(x: number) { this.a = x; this.b = 2; } }";

fn foo_definite(src: &str) -> bool {
    let pf = facts(src);
    let t = tmpl(&pf, "Foo");
    field(t, "a").definite
}

fn proves(src: &str) {
    assert!(
        foo_definite(src),
        "expected proven:\n{src}\n{}",
        facts(src).dump_text()
    );
}

fn refuses(src: &str) {
    let pf = facts(src);
    let t = tmpl(&pf, "Foo");
    assert!(
        !field(t, "a").definite,
        "expected NOT proven:\n{src}\n{}",
        pf.dump_text()
    );
    assert!(field(t, "a").reserved, "{src}\n{}", pf.dump_text());
}

fn bun_use(body: &str) -> String {
    format!(
        "{BUN}var require_foo = __commonJS(function(exports) {{\n {body}\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b, require_foo().Foo === Foo);\n"
    )
}

// ---- forms that prove ----

#[test]
fn once_bun_commonjs_proves() {
    proves(&bun_use(&format!("{FOO}\n exports.Foo = Foo;")));
}

#[test]
fn once_rolldown_commonjs_min_proves() {
    proves(&format!(
        "var __commonJSMin = (cb, mod) => () => (mod || (cb((mod = {{ exports: {{}} }}).exports, mod), cb = null), mod.exports);\n\
         var require_foo = __commonJSMin((exports) => {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b, require_foo().Foo === Foo);\n"
    ));
}

#[test]
fn once_bun_esm_proves() {
    let src = format!(
        "var __esm = (fn, res) => () => (fn && (res = fn(fn = 0)), res);\n\
         var Foo: any;\nvar init_foo = __esm(() => {{\n {FOO}\n Foo = FooC;\n}});\n\
         init_foo(); init_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    )
    .replace("class Foo {", "class FooC {");
    let pf = facts(&src);
    assert!(
        field(tmpl(&pf, "FooC"), "a").definite,
        "{src}\n{}",
        pf.dump_text()
    );
}

#[test]
fn once_rolldown_esm_min_proves() {
    let src = format!(
        "var __esmMin = (fn, res, err) => () => {{ if (err) throw err[0]; try {{ return fn && (res = fn(fn = 0)), res; }} catch (e) {{ throw err = [e], e; }} }};\n\
         var Foo: any;\nvar init_foo = __esmMin(() => {{\n {FOO}\n Foo = FooC;\n}});\n\
         init_foo(); init_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    )
    .replace("class Foo {", "class FooC {");
    let pf = facts(&src);
    assert!(
        field(tmpl(&pf, "FooC"), "a").definite,
        "{src}\n{}",
        pf.dump_text()
    );
}

#[test]
fn once_rollup_has_required_proves() {
    proves(&format!(
        "var foo: any = {{}};\nvar hasRequiredFoo: any;\n\
         function requireFoo() {{\n if (hasRequiredFoo) return foo;\n hasRequiredFoo = 1;\n {FOO}\n foo.Foo = Foo;\n return foo;\n}}\n\
         var {{ Foo }} = requireFoo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b, requireFoo().Foo === Foo);\n"
    ));
}

#[test]
fn once_nested_wrapper_proves() {
    proves(&format!(
        "{BUN}var require_outer = __commonJS(function(exports) {{\n\
           var require_inner = __commonJS(function(exports2) {{ {FOO}\n exports2.Foo = Foo; }});\n\
           exports.Foo = require_inner().Foo;\n}});\n\
         var {{ Foo }} = require_outer();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_circular_require_proves() {
    proves(&format!(
        "{BUN}var require_foo = __commonJS(function(exports) {{\n exports.early = 1;\n\
           var again = require_foo();\n {FOO}\n exports.Foo = Foo;\n exports.saw = again.early;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b, require_foo().saw);\n"
    ));
}

#[test]
fn once_disarm_in_another_closure_proves() {
    // Every other write of the flag also switches it off: still at most once.
    proves(&format!(
        "var W = (cb, mod) => {{ const f = () => (mod || cb((mod = {{ exports: {{}} }}).exports, mod), mod.exports); \
         (f as any).seal = () => {{ mod = {{ exports: {{}} }}; }}; return f; }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

// ---- forms that must NOT prove ----

#[test]
fn once_flag_rearmed_elsewhere_refuses() {
    refuses(&format!(
        "var W = (cb, mod) => {{ const f = () => (mod || cb((mod = {{ exports: {{}} }}).exports, mod), mod.exports); \
         (f as any).reset = () => {{ mod = undefined; }}; return f; }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_flag_reset_in_catch_refuses() {
    refuses(&format!(
        "var W = (cb, mod) => () => {{ try {{ mod || cb((mod = {{ exports: {{}} }}).exports, mod); }} catch (e) {{ mod = null; throw e; }} return mod.exports; }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_callback_not_a_literal_refuses() {
    refuses(&format!(
        "{BUN}var c = function(exports: any) {{\n {FOO}\n exports.Foo = Foo;\n}};\n\
         var require_foo = __commonJS(c);\nvar {{ Foo }} = require_foo();\nc({{}});\n\
         var f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_callback_passed_on_refuses() {
    refuses(&format!(
        "var keep: any;\nvar W = (cb, mod) => {{ keep = cb; return () => (mod || cb((mod = {{ exports: {{}} }}).exports, mod), mod.exports); }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nkeep({{}});\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_callback_through_arguments_refuses() {
    refuses(&format!(
        "var keep: any;\nvar W = function(cb: any, mod?: any) {{ keep = arguments; return () => (mod || cb((mod = {{ exports: {{}} }}).exports, mod), mod.exports); }};\n\
         var require_foo = W(function(exports: any) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nkeep[1] = undefined; require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_test_not_dominating_refuses() {
    refuses(&format!(
        "var W = (cb, mod) => () => {{ if (mod) {{ }} cb((mod = {{ exports: {{}} }}).exports, mod); return mod.exports; }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo(); require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_disarm_after_call_refuses() {
    // A re-entrant require from the body sees the flag still armed.
    refuses(&format!(
        "var W = (cb, mod) => () => (mod || (cb({{}}, {{}}), mod = {{ exports: {{}} }}), mod.exports);\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_reentry_before_disarm_refuses() {
    // An argument evaluated before the switch-off may re-enter the wrapper.
    refuses(&format!(
        "var W = (cb, mod) => {{ const f: any = () => (mod || cb(f(), (mod = {{ exports: {{}} }}).exports), mod.exports); return f; }};\n\
         var require_foo = W(function(x, exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_disarm_value_maybe_armed_refuses() {
    refuses(&format!(
        "var x: any = Math.random() > 2 ? {{ exports: {{}} }} : undefined;\n\
         var W = (cb, mod) => () => (mod || cb((mod = x || {{ exports: {{}} }}).exports, mod), mod.exports);\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_factory_call_in_loop_refuses() {
    refuses(&format!(
        "{BUN}var all: any[] = [];\nfor (let i = 0; i < 2; i++) {{\n\
           var r = __commonJS(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n all.push(new (r().Foo)(i));\n}}\n\
         console.log(all[0].a + all[1].b);\n"
    ));
}

#[test]
fn once_factory_in_repeated_function_refuses() {
    refuses(&format!(
        "{BUN}function mk() {{ return __commonJS(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}}); }}\n\
         var A = mk()().Foo, B = mk()().Foo;\nvar x = new A(1), y = new B(2);\nconsole.log(x.a + y.b, A === B);\n"
    ));
}

#[test]
fn once_async_callback_refuses() {
    refuses(&format!(
        "{BUN}var require_foo = __commonJS(async function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         require_foo();\nvar Foo: any = require_foo().Foo;\nvar f = Foo && new Foo(1);\nconsole.log(f && f.a);\n"
    ));
}

#[test]
fn once_generator_wrapper_refuses() {
    refuses(&format!(
        "var W = (cb, mod) => function* () {{ yield (mod || cb((mod = {{ exports: {{}} }}).exports, mod), mod.exports); }};\n\
         var require_foo = W(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var Foo = require_foo().next().value.Foo;\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_wrapper_reassigned_refuses() {
    refuses(&format!(
        "{BUN}if (Math.random() > 2) __commonJS = (cb: any) => () => cb({{}}, {{}});\n\
         var require_foo = __commonJS(function(exports) {{\n {FOO}\n exports.Foo = Foo;\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_class_in_loop_of_body_refuses() {
    refuses(&bun_use(&format!(
        "var Foo: any; for (let i = 0; i < 2; i++) {{ {FOO}\n if (i == 0) exports.Foo = Foo; }}"
    )));
}

#[test]
fn once_class_in_callback_of_body_refuses() {
    refuses(&bun_use(&format!(
        "[1, 2].forEach((i) => {{ {FOO}\n if (i == 1) exports.Foo = Foo; }});"
    )));
}

#[test]
fn once_callback_names_callee_refuses() {
    refuses(&bun_use(&format!(
        "{FOO}\n exports.Foo = Foo;\n if (!exports.again) {{ exports.again = 1; arguments.callee(exports); }}"
    )));
}

#[test]
fn once_named_callback_calls_itself_refuses() {
    refuses(&format!(
        "{BUN}var require_foo = __commonJS(function self(exports) {{\n {FOO}\n if (!exports.Foo) {{ exports.Foo = Foo; self(exports); }}\n}});\n\
         var {{ Foo }} = require_foo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_rollup_flag_reset_refuses() {
    refuses(&format!(
        "var foo: any = {{}};\nvar hasRequiredFoo: any;\n\
         function requireFoo() {{\n if (hasRequiredFoo) return foo;\n hasRequiredFoo = 1;\n {FOO}\n foo.Foo = Foo;\n return foo;\n}}\n\
         var {{ Foo }} = requireFoo();\nhasRequiredFoo = 0;\nvar g = requireFoo().Foo;\nvar f = new Foo(1), h = new g(2);\nconsole.log(f.a + h.b);\n"
    ));
}

#[test]
fn once_rollup_call_before_disarm_refuses() {
    refuses(&format!(
        "var foo: any = {{}};\nvar hasRequiredFoo: any;\n\
         function requireFoo(): any {{\n if (hasRequiredFoo) return foo;\n foo.pre = requireFoo;\n hasRequiredFoo = 1;\n {FOO}\n foo.Foo = Foo;\n return foo;\n}}\n\
         var {{ Foo }} = requireFoo();\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}

#[test]
fn once_rollup_flag_in_called_twice_scope_refuses() {
    // The flag is a local of a function called twice: one region per call.
    refuses(&format!(
        "function scope() {{ var foo: any = {{}}; var hasRequiredFoo: any;\n\
         function requireFoo() {{\n if (hasRequiredFoo) return foo;\n hasRequiredFoo = 1;\n {FOO}\n foo.Foo = Foo;\n return foo;\n}}\n\
         return requireFoo; }}\n\
         var A = scope()().Foo, B = scope()().Foo;\nvar x = new A(1), y = new B(2);\nconsole.log(x.a + y.b, A === B);\n"
    ));
}

#[test]
fn once_rollup_async_refuses() {
    refuses(&format!(
        "var foo: any = {{}};\nvar hasRequiredFoo: any;\n\
         async function requireFoo() {{\n if (hasRequiredFoo) return foo;\n hasRequiredFoo = 1;\n {FOO}\n foo.Foo = Foo;\n return foo;\n}}\n\
         requireFoo();\nvar Foo: any = foo.Foo;\nvar f = new Foo(1);\nconsole.log(f.a + f.b);\n"
    ));
}
