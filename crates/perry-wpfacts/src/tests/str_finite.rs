//! Rule R-STR-FINITE: String operations over finite sets of constants.
//! (i) `Model::str_at`: an index read `S[i]` (ECMA-262 10.4.3.5
//! StringGetOwnProperty) of a finite receiver set under one constant index
//! is the set of those code units, with `undefined` when a member is
//! shorter. (ii) `Model::replace_strs`: `S.replace(pattern, replacement)`
//! (22.1.3.19, 22.1.3.19.1 GetSubstitution) over three finite sets is the
//! replacement of every member triple.
//!
//! Each program reads `o[<expr>]` of an object with one class per key: a
//! result the rule does not name is never read.

use super::*;

const CLASSES: &str = "class A { p = 1; } class B { p = 2; } class C { p = 3; }";

/// Whether a read of `p` may see an object of `class`.
fn sees(pf: &ProgramFacts, class: &str) -> bool {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "p").collect();
    assert!(!sites.is_empty(), "site p\n{}", pf.dump_text());
    let want = format!("t.ts:{class}");
    sites.iter().any(|s| s.top || s.receivers.contains(&want))
}

/// `o` with the keys `keys` (class A, B, C in order); `pick(c)` reads
/// `o[expr]` for each `c` of `values`.
fn program(pre: &str, keys: [&str; 3], expr: &str, values: &str) -> String {
    let [a, b, c] = keys;
    format!(
        "{CLASSES}
        {pre}
        const o: any = {{ '{a}': new A(), '{b}': new B(), '{c}': new C() }};
        function pick(c: any): any {{ const v = o[{expr}]; return v ? v.p : 0; }}
        for (const c of [{values}]) {{ console.log(pick(c)); }}"
    )
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("strfinite".into()),
        ..Default::default()
    }
}

#[test]
fn an_index_read_of_a_finite_set_is_its_units() {
    let src = program("", ["f", "i", "z"], "c[0]", "'float', 'int'");
    let pf = facts(&src);
    assert!(
        sees(&pf, "A") && sees(&pf, "B") && !sees(&pf, "C"),
        "{}",
        pf.dump_text()
    );
    // Negative control `strfinite`: any one-unit String.
    let pf = facts_with(&src, sabotage());
    assert!(sees(&pf, "C"), "{}", pf.dump_text());
}

#[test]
fn a_shorter_member_reads_undefined() {
    // 'f'[1] and ''[1] are undefined, 'ai'[1] is 'i'.
    let pf = facts(&program(
        "",
        ["f", "i", "undefined"],
        "c[1]",
        "'f', 'ai', ''",
    ));
    assert!(
        sees(&pf, "B") && sees(&pf, "C") && !sees(&pf, "A"),
        "{}",
        pf.dump_text()
    );
    let pf = facts(&program("", ["f", "i", "undefined"], "c[0]", "'f', 'i'"));
    assert!(
        sees(&pf, "A") && sees(&pf, "B") && !sees(&pf, "C"),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_key_that_is_not_one_index_reads_any_unit() {
    for expr in [
        "c[c.length - 1]",
        "c[o ? 1 : 0]",
        "c['1']",
        "c[1n as any]",
        "c[[1] as any]",
        "c[{ toString() { return '1'; } } as any]",
    ] {
        let pf = facts(&program("", ["f", "i", "z"], expr, "'fz', 'iz'"));
        assert!(sees(&pf, "C"), "{expr}\n{}", pf.dump_text());
    }
    // `-0` is the key "0" (6.1.6.1.20 Number::toString).
    for expr in ["c[-0]", "c[c ? -0 : 1]"] {
        let pf = facts(&program("", ["f", "i", "z"], expr, "'fz', 'iz'"));
        assert!(
            sees(&pf, "A") && sees(&pf, "B"),
            "{expr}\n{}",
            pf.dump_text()
        );
    }
    // No index: -1 and a fraction are no own index of a String.
    for expr in ["c[-1]", "c[0.5]", "c[7]"] {
        let pf = facts(&program("", ["f", "i", "undefined"], expr, "'fz', 'iz'"));
        assert!(sees(&pf, "C"), "{expr}\n{}", pf.dump_text());
    }
}

/// Code units, not code points: a member that is not ASCII reads as any
/// String (a surrogate pair's first unit is no constant of the program).
#[test]
fn a_member_that_is_not_ascii_reads_any_unit() {
    let pf = facts(&program(
        "",
        ["f", "i", "z"],
        "c[1]",
        "'\\u{1F600}z', '\\u00e9z', 'iz'",
    ));
    assert!(sees(&pf, "C"), "{}", pf.dump_text());
    let pf = facts(&program("", ["f", "i", "z"], "c[2]", "'\\u{1F600}z'"));
    assert!(sees(&pf, "C"), "{}", pf.dump_text());
}

#[test]
fn other_receivers_read_as_before() {
    for (expr, values, class) in [
        ("new String(c)[1]", "'fz'", "C"),
        ("Object(c)[1]", "'fz'", "C"),
        ("c[1]", "'ai', ['f', 'z']", "C"),
        ("c[1]", "'ai', ['f', 'z']", "B"),
        ("c[0]", "'z', { 0: 'f' }", "A"),
        ("c[0]", "'z', { 0: 'f' }", "C"),
        ("(c + 'z')[1]", "'f', 'i'", "C"),
        ("(c + c)[1]", "'z'", "C"),
        ("c.toUpperCase().toLowerCase()[0]", "'z'", "C"),
        ("String(c)[0]", "1, 'z'", "C"),
        ("c[0][0]", "'z'", "C"),
        ("c[0]", "5, 'z'", "C"),
    ] {
        let pf = facts(&program("", ["f", "i", "z"], expr, values));
        assert!(
            sees(&pf, class),
            "{expr} of {values}: {class}\n{}",
            pf.dump_text()
        );
    }
    // An own numeric property written on a String object (past its units)
    // and on an object made from one.
    for pre in [
        "const w: any = new String('fi'); w[5] = 'z';",
        "const w: any = Object('fi'); w['5'] = 'z';",
        "const w: any = Object.assign(new String('fi'), { 5: 'z' });",
    ] {
        let pf = facts(&program(pre, ["f", "i", "z"], "(c ? w : c)[5]", "'fz'"));
        assert!(sees(&pf, "C"), "{pre}\n{}", pf.dump_text());
    }
}

/// Past its units a String reads its prototype chain (10.4.3.1, 10.1.8.1):
/// a value the program stored there under an index key, however either key
/// is written.
#[test]
fn a_store_on_the_prototype_chain_under_an_index_is_read() {
    for holder in ["String.prototype", "Object.prototype"] {
        for store in [
            "const k: any = 5; sp[k]",
            "sp[5]",
            "sp['5']",
            "sp[process.argv.length]",
        ] {
            for read in ["c[5]", "c['5']", "c[c ? 5 : 6]", "c[RUN]"] {
                let pre = format!("const sp: any = {holder}; {store} = 'z';");
                let src = match read {
                    // A for-in run's constant key.
                    "c[RUN]" => program(&pre, ["f", "i", "z"], "at(c)", "'f'").replace(
                        "function pick",
                        "function at(c: any): any { let r; for (const k in { 5: 1 }) { r = c[k]; } return r; }
        function pick",
                    ),
                    _ => program(&pre, ["f", "i", "z"], read, "'f'"),
                };
                let pf = facts(&src);
                assert!(
                    sees(&pf, "C"),
                    "{holder} {store} {read}\n{}",
                    pf.dump_text()
                );
            }
        }
    }
}

#[test]
fn a_replace_over_finite_sets_is_every_member_triple() {
    let src = program(
        "",
        ["mat2", "mat3", "vec2"],
        "c.replace('vec', 'mat')",
        "'vec2', 'vec3'",
    );
    let pf = facts(&src);
    assert!(
        sees(&pf, "A") && sees(&pf, "B") && !sees(&pf, "C"),
        "{}",
        pf.dump_text()
    );
    // Negative control `strfinite`: any String.
    let pf = facts_with(&src, sabotage());
    assert!(sees(&pf, "C"), "{}", pf.dump_text());
    // Three sets: 'ab' and 'cd' with 'a' or 'c' replaced by 'x' or 'y'.
    let pre = "const qs = ['a', 'c']; const rs = ['x', 'y'];";
    let expr = "c.replace(qs[o ? 0 : 1], rs[o ? 1 : 0])";
    for (keys, a, b) in [
        (["xb", "yd", "zz"], true, true),
        (["ab", "cd", "zz"], true, true),
        (["yb", "xd", "ay"], true, true),
    ] {
        let pf = facts(&program(pre, keys, expr, "'ab', 'cd'"));
        assert!(
            sees(&pf, "A") == a && sees(&pf, "B") == b && !sees(&pf, "C"),
            "{keys:?}\n{}",
            pf.dump_text()
        );
    }
}

/// GetSubstitution per member: `$$`, `$&`, `` $` ``, `$'`, and a `$` that
/// names no capture stays as written.
#[test]
fn a_dollar_pattern_is_substituted_per_member() {
    for (repl, key) in [
        ("$&$&", "vecvec2"),
        ("$$", "$2"),
        ("[$`]", "[]2"),
        ("[$']", "[2]2"),
        ("$1$<a>$", "$1$<a>$2"),
    ] {
        let pf = facts(&program(
            "",
            [key, "vec2", "other"],
            &format!("c.replace('vec', \"{repl}\")"),
            "'vec2'",
        ));
        assert!(
            sees(&pf, "A") && !sees(&pf, "B") && !sees(&pf, "C"),
            "{repl}\n{}",
            pf.dump_text()
        );
        let pf = facts(&program(
            "",
            [key, "vec2", "x3"],
            &format!("c.replace('vec', c === 'vec2' ? \"{repl}\" : 'x')"),
            "'vec2', 'vec3'",
        ));
        assert!(
            sees(&pf, "A") && sees(&pf, "C") && !sees(&pf, "B"),
            "{repl}\n{}",
            pf.dump_text()
        );
    }
}

/// Above the per-step limit (17 receivers x 16 replacements) the result is
/// any String, as before the rule.
#[test]
fn a_product_above_the_limit_is_any_string() {
    let recvs: Vec<String> = (0..17).map(|i| format!("'a{i}'")).collect();
    let repls: Vec<String> = (0..16).map(|i| format!("'r{i}'")).collect();
    let pre = format!("const rs = [{}]; let ri = 0;", repls.join(", "));
    let pf = facts(&program(
        &pre,
        ["r0", "r1", "zz"],
        "c.replace(c, rs[ri++ % 16]).replace('r15', 'zz')",
        &recvs.join(", "),
    ));
    assert!(sees(&pf, "C"), "{}", pf.dump_text());
}

#[test]
fn other_replace_operands_read_as_before() {
    for (pre, expr, values, class) in [
        ("", "c.replace(/vec/, 'mat')", "'vec2'", "A"),
        ("", "c.replace('vec', () => 'mat')", "'vec2'", "A"),
        ("", "c.replace('vec', (m: string) => m)", "'vec2'", "C"),
        ("", "new String(c).replace('vec', 'mat')", "'vec2'", "A"),
        (
            "",
            "c.replace({ [Symbol.replace]() { return 'vec2'; } } as any, 'mat')",
            "'vec2'",
            "C",
        ),
        (
            "",
            "c.replace({ toString() { return '2'; } } as any, '3').replace('vec', 'mat')",
            "'vec2'",
            "B",
        ),
        (
            "",
            "c.replace('vec', { toString() { return 'vec'; } } as any)",
            "'vec2'",
            "C",
        ),
        // The run time refuses a store over a builtin String method (a
        // TypeError; fixture s5): the read after a caught one is the
        // builtin's.
        (
            "try { (String.prototype as any).replace = function () { return 'vec2'; }; } catch (e) {}",
            "c.replace('vec', 'mat')",
            "'vec2'",
            "A",
        ),
        ("", "c.replace('vec', 'mat')", "'vec2', 5 as any", "A"),
        (
            "",
            "c.replaceAll('2', '3').replace('vec', 'mat')",
            "'vec2'",
            "B",
        ),
        (
            "",
            "c.replace(2 as any, 3 as any).replace('vec', 'mat')",
            "'vec2'",
            "B",
        ),
        (
            "",
            "c.replace(undefined as any, 'mat2')",
            "'undefined'",
            "A",
        ),
        ("", "c.replace('\\u00e9', 'mat')", "'\\u00e92'", "A"),
    ] {
        let pf = facts(&program(pre, ["mat2", "mat3", "vec2"], expr, values));
        assert!(
            sees(&pf, class),
            "{expr} of {values}: {class}\n{}",
            pf.dump_text()
        );
    }
}

/// `src` in the four worklist orders, with a negative control or without.
fn in_orders(src: &str, control: Option<&str>) -> Vec<(String, ProgramFacts)> {
    use crate::model::WlOrder;
    [
        WlOrder::Fifo,
        WlOrder::Lifo,
        WlOrder::Shuffle(1),
        WlOrder::Shuffle(2),
    ]
    .into_iter()
    .map(|order| {
        let name = match order {
            WlOrder::Fifo => "fifo".to_string(),
            WlOrder::Lifo => "lifo".to_string(),
            WlOrder::Shuffle(n) => format!("shuffle:{n}"),
        };
        let cfg = FactsConfig {
            sabotage: control.map(str::to_string),
            wl_order: Some(order),
            ..Default::default()
        };
        (name, facts_with(src, cfg))
    })
    .collect()
}

/// Rule REPLACE-RECV: values beside the Strings that find no built-in
/// `replace` are no receivers of it (ECMA-262 13.3.6.1, 7.3.2 GetV).
#[test]
fn other_values_beside_the_strings_do_not_widen_a_replace() {
    let pre = "class Kind { tag = 'k'; } class Own { replace(): any { return 'mat3'; } }";
    for other in [
        "new Kind()",
        "{ a: 1 }",
        "[1, 'vec9']",
        "() => 1",
        "5",
        "true",
        "null",
        "undefined",
        "new Own()",
    ] {
        let src = program(
            pre,
            ["mat2", "mat3", "vec2"],
            "c.replace('vec', 'mat')",
            &format!("'vec2', {other} as any, 'vec3'"),
        );
        for (order, pf) in in_orders(&src, None) {
            assert!(
                sees(&pf, "A") && sees(&pf, "B") && !sees(&pf, "C"),
                "{other} {order}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// An object whose own lookup of `replace` ends at the built-in stays a
/// receiver: ToString makes a String of it that no entry of the receiver
/// node names. Control `replrecv`: the node is read, the result is lost.
#[test]
fn a_converted_receiver_is_any_string_beside_the_strings() {
    let to9 = "toString() { return 'vec9'; }";
    let own = format!("const own: any = {{ replace: String.prototype.replace, {to9} }};");
    let plain = format!("const own: any = {{ {to9} }};");
    let heir = format!(
        "class Heir {{ {to9} }} Object.setPrototypeOf(Heir.prototype, String.prototype);
        const own: any = new Heir();"
    );
    let late = format!(
        "const own: any = {{ {to9} }};
        function relink(x: any) {{ Object.setPrototypeOf(x, String.prototype); }}"
    );
    let direct = "c.replace('vec', 'mat')";
    let member = "String.prototype.replace";
    let called = format!("{member}.call(c, 'vec', 'mat')");
    let applied = format!("{member}.apply(c, ['vec', 'mat'])");
    let reflect = format!("Reflect.apply({member}, c, ['vec', 'mat'])");
    let bound = format!("{member}.bind(c)('vec', 'mat')");
    let relinked = format!("(relink(own), {direct})");
    let mut kept = Vec::new();
    for (what, pre, expr, value) in [
        ("own property", &*own, direct, "own"),
        ("inherits", &*heir, direct, "own"),
        ("relinked later", &*late, &*relinked, "own"),
        ("wrapper", "", direct, "new String('vec9')"),
        ("call", &*plain, &*called, "own"),
        ("apply", &*plain, &*applied, "own"),
        ("Reflect.apply", &*plain, &*reflect, "own"),
        ("bind", &*plain, &*bound, "own"),
        ("call on an array", "", &*called, "['vec9']"),
    ] {
        let src = program(
            pre,
            ["mat2", "mat9", "zz"],
            expr,
            &format!("'vec2', {value} as any"),
        );
        for (order, pf) in in_orders(&src, None) {
            assert!(
                sees(&pf, "A") && sees(&pf, "B"),
                "{what} {order}\n{}",
                pf.dump_text()
            );
        }
        for (order, pf) in in_orders(&src, Some("replrecv")) {
            if sees(&pf, "B") {
                kept.push(format!("{what} {order}"));
            }
        }
    }
    // These are any String for a second reason, which the control does not
    // touch.
    let orders = ["fifo", "lifo", "shuffle:1", "shuffle:2"];
    let twice = ["inherits", "relinked later", "apply", "Reflect.apply"];
    let want = twice.map(|w| orders.map(|o| format!("{w} {o}"))).concat();
    assert_eq!(kept, want);
}

/// A `replace` the program writes for other kinds: their call is the
/// written function's, a converted one where that is the built-in.
#[test]
fn a_written_replace_of_another_prototype_stays_visible() {
    for (holder, value, key) in [
        ("Number", "59", "x9"),
        ("Boolean", "true", "true"),
        ("Array", "['59']", "x9"),
    ] {
        for fun in [
            "String.prototype.replace",
            "function (this: any) { return ['x9', 'true'][String(this).length % 2]; }",
        ] {
            let src = program(
                &format!("({holder}.prototype as any).replace = {fun};"),
                ["x2", key, "zz"],
                "c.replace('5', 'x')",
                &format!("'52', {value} as any"),
            );
            for (order, pf) in in_orders(&src, None) {
                assert!(
                    sees(&pf, "A") && sees(&pf, "B"),
                    "{holder} {value} {fun} {order}\n{}",
                    pf.dump_text()
                );
            }
        }
    }
}

/// The run time refuses a new member of `Object.prototype` (a TypeError):
/// an object finds no `replace` after a caught one.
#[test]
fn a_refused_replace_of_object_prototype_finds_nothing() {
    let src = program(
        "try { (Object.prototype as any).replace = String.prototype.replace; } catch (e) {}",
        ["x2", "x9", "zz"],
        "c.replace('5', 'x')",
        "'52', { toString() { return '59'; } } as any",
    );
    for (order, pf) in in_orders(&src, None) {
        assert!(
            sees(&pf, "A") && !sees(&pf, "B") && !sees(&pf, "C"),
            "{order}\n{}",
            pf.dump_text()
        );
    }
}

/// The String reaches the receiver after the object, over a chain of calls,
/// a field and a captured variable: every order names its result.
#[test]
fn a_string_that_arrives_after_an_object_is_replaced() {
    let pre = "class Kind { tag = 'k'; }
        let late: any = new Kind(); const box: any = { v: new Kind() };
        function id(x: any): any { return x; }
        function turn(x: any): any { return x.replace('vec', 'mat'); }
        function set(x: any) { late = id(id(x)); box.v = id(late); }
        function first(): any { try { return turn(late); } catch (e) { return ''; } }";
    for read in ["turn(late)", "turn(box.v)", "turn(id(box.v))"] {
        let src = program(
            pre,
            ["mat2", "mat3", "vec2"],
            &format!("(first(), set(c), {read})"),
            "'vec2', new Kind() as any, 'vec3'",
        );
        for (order, pf) in in_orders(&src, None) {
            assert!(
                sees(&pf, "A") && sees(&pf, "B") && !sees(&pf, "C"),
                "{read} {order}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// Rule REPLACE-ENTRY: a known end behind a Number's text keeps its form
/// through `replace`; a match that may touch the unknown text does not.
#[test]
fn a_partly_known_string_keeps_its_known_part() {
    let keys = ["5mat2", "zz", "5vec2"];
    let n = "process.argv.length * 5";
    let values = "'vec2', 'vec3'";
    for (expr, a, exact) in [
        (format!("({n} + 'vec2').replace('vec', 'mat')"), true, true),
        (
            format!("({n} + 'vec2vec').replace('vec', 'mat')"),
            false,
            true,
        ),
        (format!("({n} + '').replace('vec', 'mat')"), false, true),
        (format!("({n} + 'vec2').replace('vec', '$&')"), true, false),
        (format!("({n} + 'vec2').replace('5', 'mat')"), true, false),
    ] {
        let src = program("", keys, &expr, values);
        for (order, pf) in in_orders(&src, None) {
            assert_eq!(sees(&pf, "A"), a, "{expr} {order}");
            assert_eq!(!sees(&pf, "C"), exact, "{expr} {order}");
            assert_eq!(!sees(&pf, "B"), exact, "{expr} {order}");
        }
    }
}

/// A String that grows through `replace` in a loop ends at the per-step
/// limit: any String, in every order.
#[test]
fn a_replace_that_grows_its_own_receiver_ends() {
    for start in ["process.argv.length * 5 + 'a'", "'a'"] {
        let src = program(
            "function grow(s: any): any {
                for (let i = 0; i < 300; i++) { s = s.replace('a', 'aa'); }
                return s;
            }",
            ["a", "aa", "zz"],
            &format!("grow({start})"),
            "1",
        );
        for (order, pf) in in_orders(&src, None) {
            assert!(sees(&pf, "C"), "{start} {order}\n{}", pf.dump_text());
        }
    }
}
