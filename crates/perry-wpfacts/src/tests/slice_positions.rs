//! Rules R-SLICE-POS and R-CONCAT-POS (`solve/index_copy.rs`): element `k`
//! of `a.slice(s, ..)` is element `s + k` of `a` (ECMA-262 23.1.3.28), the
//! items of `a.concat(..)` stand one after the other (23.1.3.2), and an Array
//! argument gives its elements, never itself, unless its
//! `@@isConcatSpreadable` may say otherwise (23.1.3.2.1).

use super::*;

const HEAD: &str = "declare function ext(x?: any): any;
     class Aa { k = 1; m() { return 2; } }
     class Bb { p = 1; }
     class Cc { c = 'x'; }
";

/// The receivers of the read `.q` in `body`, and whether it may be unknown.
fn recv_with(body: &str, sabotage: Option<&str>) -> (Vec<String>, bool) {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    let pf = facts_with(&format!("{HEAD}\n{body}"), cfg);
    let s = site(&pf, "q");
    (s.receivers.clone(), s.top)
}

fn sees(r: &(Vec<String>, bool), what: &str) -> bool {
    // An array literal's token is `[lit#n]`, a rest array's `[rest#n]`.
    let array = |n: &String| what == "Array" && n.contains(":[");
    r.1 || r.0.iter().any(|n| n.contains(what) || array(n))
}

/// `body` reads `.q` of exactly the classes `on` of Aa, Bb, Cc and Array.
#[track_caller]
fn exact(body: &str, on: &[&str]) {
    let r = recv_with(body, None);
    for c in ["Aa", "Bb", "Cc", "Array"] {
        assert_eq!(sees(&r, c), on.contains(&c), "{c} in {body}: {r:?}");
    }
}

/// `body` reads `.q` of at least the classes `on`.
#[track_caller]
fn holds(body: &str, on: &[&str]) {
    let r = recv_with(body, None);
    for c in on {
        assert!(sees(&r, c), "{c} in {body}: {r:?}");
    }
}

/// `f`'s rest array (Aa, Bb, Cc) as `r`, read by `body`.
fn rest(body: &str) -> String {
    format!(
        "function f(...r: any[]): any {{ {body} }}
         f(new Aa(), new Bb(), new Cc());"
    )
}

#[test]
fn a_slice_from_the_front_keeps_every_position() {
    for args in [
        "",
        "0",
        "undefined",
        "0, ext()",
        "0, -1",
        "0, undefined",
        "undefined, 2",
    ] {
        exact(
            &rest(&format!("const a = r.slice({args}); return a[0].q;")),
            &["Aa"],
        );
        exact(
            &rest(&format!("const a = r.slice({args}); return a[1].q;")),
            &["Bb"],
        );
        exact(
            &format!("const a: any[] = [new Aa(), new Bb()].slice({args}); a[1].q;"),
            &["Bb"],
        );
    }
}

#[test]
fn a_slice_from_a_constant_moves_every_position() {
    exact(&rest("const a = r.slice(1); return a[0].q;"), &["Bb"]);
    exact(
        &rest("const a = r.slice(1, ext()); return a[1].q;"),
        &["Cc"],
    );
    exact(
        &rest("const s = 2; const a = r.slice(s); return a[0].q;"),
        &["Cc"],
    );
    exact(
        "const a: any[] = [new Aa(), new Bb()].slice(1); a[0].q;",
        &["Bb"],
    );
    // A copy of a copy from the front.
    exact(
        &rest("const a = r.slice(1).slice(0, 2); return a[0].q;"),
        &["Bb"],
    );
}

#[test]
fn a_slice_from_an_unknown_or_negative_start_holds_every_element() {
    for start in [
        "-1",
        "ext()",
        "+ext()",
        "ext() ? 0 : 1",
        "null as any",
        "0.5",
    ] {
        holds(
            &rest(&format!("const a = r.slice({start}); return a[0].q;")),
            &["Aa", "Bb", "Cc"],
        );
    }
}

#[test]
fn a_slice_of_arguments_keeps_positions() {
    let f = |body: &str| {
        format!(
            "function f(): any {{ {body} }}
             (f as any)(new Aa(), new Bb());"
        )
    };
    exact(
        &f("const a = Array.prototype.slice.call(arguments, 1); return a[0].q;"),
        &["Bb"],
    );
    exact(
        &f("const a = Array.prototype.slice.call(arguments); return a[0].q;"),
        &["Aa"],
    );
}

/// A loop asks for no index without end, and its reads see every element.
#[test]
fn a_repeated_slice_ends_and_holds_every_element() {
    holds(
        &rest("let a = r; while (ext()) a = a.slice(1); return a[0].q;"),
        &["Aa", "Bb", "Cc"],
    );
    holds(
        "function f(...r: any[]): any { if (ext()) return f(...r.slice(1)); return r[0].q; }
         f(new Aa(), new Bb(), new Cc());",
        &["Aa", "Bb", "Cc"],
    );
}

#[test]
fn a_receiver_written_before_holds_every_element() {
    for write in [
        "r.push(new Cc());",
        "r.length = 1; r.push(new Cc());",
        "r[ext()] = new Cc();",
        "r.reverse();",
        "r.unshift(new Cc());",
        "ext(r);",
    ] {
        holds(
            &rest(&format!("{write} const a = r.slice(0); return a[0].q;")),
            &["Aa", "Bb", "Cc"],
        );
    }
}

#[test]
fn a_store_at_one_index_of_the_receiver_reaches_that_index() {
    exact(
        &rest("r[1] = new Cc(); const a = r.slice(0); return a[1].q;"),
        &["Bb", "Cc"],
    );
    exact(
        &rest("r[1] = new Cc(); const a = r.slice(0); return a[0].q;"),
        &["Aa"],
    );
}

#[test]
fn an_accessor_on_an_index_is_seen() {
    holds(
        &rest(
            "Object.defineProperty(r, 0, { get() { return new Cc(); } });
             const a = r.slice(0); return a[0].q;",
        ),
        &["Cc"],
    );
    holds(
        "class L extends Array<any> { get 0(): any { return new Cc(); } }
         const l: any = new L(); const a = l.slice(0); a[0].q;",
        &["Cc"],
    );
    holds(
        "const l: any[] = [, new Bb()]; Object.setPrototypeOf(l, { get 0() { return new Cc(); } });
         const a = Array.prototype.slice.call(l, 0); a[0].q;",
        &["Cc"],
    );
}

#[test]
fn a_hole_keeps_its_position() {
    exact(
        "const a: any[] = [new Aa(), , new Bb()].slice(0); a[0].q;",
        &["Aa", "Bb"],
    );
}

#[test]
fn a_subclass_and_a_proxy_give_every_element() {
    holds(
        "class L extends Array<any> {}
         const l = new L(); l.push(new Aa(), new Bb());
         const a: any = l.slice(0); a[0].q;",
        &["Aa", "Bb"],
    );
    holds(
        "class L extends Array<any> { static get [Symbol.species]() { return Array; } }
         const l = new L(); l.push(new Aa(), new Bb());
         const a: any = l.slice(0); a[0].q;",
        &["Aa", "Bb"],
    );
    holds(
        "const l: any = new Proxy([new Aa(), new Bb()], { get(t: any, k: any) { return k === '0' ? new Cc() : t[k]; } });
         const a: any = l.slice(0); a[0].q;",
        &["Cc"],
    );
}

#[test]
fn a_write_into_the_copy_stays_there() {
    exact(
        &rest("const a = r.slice(0); a[0] = new Cc(); return r[0].q;"),
        &["Aa"],
    );
    holds(
        &rest("const a = r.slice(0); a[0] = new Cc(); return a[0].q;"),
        &["Aa", "Cc"],
    );
    holds(
        &rest("const a = r.slice(0); a.reverse(); return a[0].q;"),
        &["Aa", "Bb", "Cc"],
    );
    holds(
        &rest("const a = r.slice(0); a.shift(); return a[0].q;"),
        &["Bb"],
    );
}

/// Another method at the same call makes another array.
#[test]
fn a_computed_method_name_keeps_the_other_results() {
    holds(
        "const l: any[] = [new Aa(), new Bb()];
         const a = (l as any)[ext() ? 'slice' : 'toReversed'](); a[0].q;",
        &["Aa", "Bb"],
    );
    holds(
        "const l: any[] = [new Aa(), new Bb()];
         const a = (l as any)[ext() ? 'slice' : 'splice'](0); a[1].q;",
        &["Aa", "Bb"],
    );
}

#[test]
fn concat_items_stand_one_after_the_other() {
    let c = "const l: any[] = [new Aa()]; const a: any[] = l.concat([new Bb()], new Cc() as any);";
    exact(&format!("{c} a[0].q;"), &["Aa"]);
    exact(&format!("{c} a[1].q;"), &["Bb"]);
    exact(&format!("{c} a[2].q;"), &["Cc"]);
    let c = "const l: any[] = [new Aa()]; const a: any[] = l.concat(new Bb() as any, [new Cc()]);";
    exact(&format!("{c} a[0].q;"), &["Aa"]);
    // Bb is no array; that nothing makes it spreadable (of length 0) is not
    // looked at, so what follows it may stand in its place.
    holds(&format!("{c} a[1].q;"), &["Bb"]);
    holds(&format!("{c} a[2].q;"), &["Cc"]);
}

#[test]
fn concat_after_an_unknown_length_reaches_every_later_index() {
    let c = "const l: any[] = [new Aa()]; if (ext()) l.push(new Aa());
             const a: any[] = l.concat([new Bb(), new Cc()]);";
    // The length of `l` starts at 1 and never falls.
    exact(&format!("{c} a[0].q;"), &["Aa"]);
    exact(&format!("{c} a[1].q;"), &["Aa", "Bb", "Cc"]);
    let c = "const l: any[] = [new Aa()]; if (ext()) l.pop();
             const a: any[] = l.concat([new Bb()]);";
    exact(&format!("{c} a[0].q;"), &["Aa", "Bb"]);
}

#[test]
fn concat_never_holds_a_spreadable_array_itself() {
    exact(
        "const a: any[] = ([] as any[]).concat([new Aa()], [new Bb()]); for (const x of a) x.q;",
        &["Aa", "Bb"],
    );
    let r = recv_with(
        "const a: any[] = ([] as any[]).concat([new Aa()]); for (const x of a) x.q;",
        Some("slicepos"),
    );
    assert!(sees(&r, "Array"), "rule off: {r:?}");
}

#[test]
fn concat_holds_an_array_that_may_not_be_spreadable() {
    for set in [
        "(l as any)[Symbol.isConcatSpreadable] = false;",
        "(l as any)[ext()] = false;",
        "Object.defineProperty(l, Symbol.isConcatSpreadable, { value: false });",
        "Object.assign(l, { [Symbol.isConcatSpreadable]: false });",
        "Object.setPrototypeOf(l, { [Symbol.isConcatSpreadable]: false });",
        "(Array.prototype as any)[Symbol.isConcatSpreadable] = false;",
        "Object.defineProperty(Object.prototype, Symbol.isConcatSpreadable, { get() { return false; } });",
        "ext(l);",
    ] {
        holds(
            &format!(
                "const l: any[] = [new Aa()]; {set} const a: any[] = ([] as any[]).concat(l); a[0].q;"
            ),
            &["Aa", "Array"],
        );
        // The receiver is an item too.
        holds(
            &format!(
                "const l: any[] = [new Aa()]; {set} const a: any[] = Array.prototype.concat.call(l, 1); a[0].q;"
            ),
            &["Aa", "Array"],
        );
    }
    let r = recv_with(
        "const l: any[] = [new Aa()]; (l as any)[Symbol.isConcatSpreadable] = false;
         const a: any[] = ([] as any[]).concat(l); a[0].q;",
        Some("slicepos-spreads"),
    );
    assert!(!sees(&r, "Array"), "the control drops the array: {r:?}");
}

#[test]
fn concat_of_a_spreadable_object_and_of_a_spread_holds_the_elements() {
    holds(
        "const o: any = { length: 1, 0: new Bb(), [Symbol.isConcatSpreadable]: true };
         const a: any[] = ([new Aa()] as any[]).concat(o); a[1].q;",
        &["Bb"],
    );
    holds(
        "const ys: any[] = [[new Bb()], new Cc()];
         const a: any[] = ([new Aa()] as any[]).concat(...ys); a[1].q;",
        &["Bb", "Cc"],
    );
}

/// Negative control: slot `i` takes the position after its own.
#[test]
fn the_wrong_position_is_seen() {
    let r = recv_with(
        &rest("const a = r.slice(0); return a[0].q;"),
        Some("slicepos-next"),
    );
    assert!(!sees(&r, "Aa") && sees(&r, "Bb"), "{r:?}");
    let r = recv_with(
        &rest("const a = r.slice(0); return a[0].q;"),
        Some("slicepos"),
    );
    assert!(sees(&r, "Aa") && sees(&r, "Bb"), "rule off: {r:?}");
}

/// A maker of functions with a limit on their arguments: `short` fills a
/// short list up, `long` cuts a long one (the three.js node proxy).
fn limited(short: &str, long: &str, read: &str) -> String {
    format!(
        "class P {{ a: any; b: any; constructor(a: any, b: any) {{ this.a = a; this.b = b; }} }}
         const make: any = function (K: any) {{
             let min: any, max: any;
             function verify(params: any[]) {{
                 if (min !== undefined && params.length < min) return {short};
                 else if (max !== undefined && params.length > max) return {long};
                 return params;
             }}
             const fn: any = (...params: any[]) => {{ const l = verify(params); return new K(l[0], l[1]); }};
             fn.limit = (...p: any[]) => {{ [min, max] = p; return fn; }};
             return fn;
         }};
         const f = make(P).limit(1, 2);
         f(new Aa(), new Bb()).{read}.q;"
    )
}

#[test]
fn a_cut_argument_list_keeps_its_positions() {
    let cut = "params.slice(0, max)";
    exact(&limited("params", cut, "a"), &["Aa"]);
    exact(&limited("params", cut, "b"), &["Bb"]);
    let r = recv_with(&limited("params", cut, "a"), Some("slicepos"));
    assert!(sees(&r, "Bb"), "rule off: {r:?}");
}

/// The filled up list: no position holds another argument or the filling
/// array itself. The call passes two arguments and `min` is 1, so the list
/// is never filled up (rule R-REST-LEN): no Number stands at an index.
#[test]
fn a_filled_up_argument_list_keeps_its_positions() {
    let fill = "params.concat(new Array(min - params.length).fill(0))";
    exact(&limited(fill, "params", "a"), &["Aa"]);
    exact(&limited(fill, "params", "b"), &["Bb"]);
    let r = recv_with(&limited(fill, "params", "a"), None);
    assert!(!r.0.iter().any(|n| n.contains("number")), "{r:?}");
    let r = recv_with(&limited(fill, "params", "a"), Some("slicepos"));
    assert!(sees(&r, "Bb") && sees(&r, "Array"), "rule off: {r:?}");
}

/// Ways to put a `Bb` under index 0 of `o` whose key is the String `"0"`.
const NAMED_WRITES: [&str; 9] = [
    "o['0'] = new Bb();",
    "const k = '0'; o[k] = new Bb();",
    "[o['0']] = [new Bb()];",
    "Object.assign(o, { 0: new Bb() });",
    "Object.assign(o, [new Bb()]);",
    "Object.defineProperty(o, '0', { value: new Bb() });",
    "Object.defineProperties(o, { 0: { value: new Bb() } });",
    "Reflect.set(o, '0', new Bb());",
    "Reflect.defineProperty(o, '0', { value: new Bb() });",
];

#[test]
fn a_write_under_an_index_name_reaches_the_positions() {
    for w in NAMED_WRITES {
        for copy in ["s.slice()", "s.concat([])", "s"] {
            let before = format!("const s: any[] = [new Aa()]; const o: any = {copy};");
            holds(&format!("{before} {w} o[0].q;"), &["Bb"]);
            holds(&format!("{before} {w} o.slice()[0].q;"), &["Bb"]);
            holds(&format!("{before} {w} o.concat([])[0].q;"), &["Bb"]);
        }
        // Into a rest array, and into a copy of it.
        holds(
            &rest(&format!("const o: any = r; {w} return o[0].q;")),
            &["Bb"],
        );
        holds(
            &rest(&format!("const o: any = r.slice(); {w} return o[0].q;")),
            &["Bb"],
        );
        // Into the source, before the copy.
        holds(
            &rest(&format!("const o: any = r; {w} return r.slice()[0].q;")),
            &["Bb"],
        );
    }
}

#[test]
fn a_read_under_an_index_name_moves_nothing() {
    let body = "const o: any = r.slice(); ext(o['1'].k); return o[0].q;";
    exact(&rest(body), &["Aa"]);
    // A store under a name of a rest array writes that index alone.
    let body = "const o: any = r; o['2'] = new Bb(); return o[0].q;";
    exact(&rest(body), &["Aa"]);
}

#[test]
fn a_hole_reads_the_index_of_the_prototype() {
    for read in [
        "s.slice(1)[0]",
        "s.slice()[1]",
        "s.concat([])[1]",
        "s.at(1)",
        "s.map((z: any) => z)[1]",
    ] {
        let body = format!(
            "const s: any = [new Aa(), new Aa()];
             const p: any = Object.create(Array.prototype); p['1'] = new Bb();
             delete s[1]; Object.setPrototypeOf(s, p); {read}.q;"
        );
        holds(&body, &["Bb"]);
    }
}
