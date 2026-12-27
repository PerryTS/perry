//! Rule R-SPLIT-CONST, ECMA-262 22.1.3.23 `String.prototype.split`: the
//! elements of the result are the pieces of the constants the receiver and
//! the separator hold (`Model::split_strs`). The fixtures read `o[piece].v`:
//! `o` has `P` values (with `v`) under some keys and `Q` values under
//! others, so the receivers of `.v` name the pieces the solve allows.

use super::*;

/// The class names among the receivers of the read sites of `key` that are
/// not a constructor's own `this.key` store (those name one class).
fn receivers(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut sites = 0;
    for s in pf.sites.iter().filter(|s| s.key == key) {
        sites += 1;
        for r in &s.receivers {
            let name = r.rsplit(':').next().unwrap_or(r).to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        assert!(!s.top, "{}", pf.dump_text());
    }
    assert!(
        sites >= 2,
        "the fixture has a read of .{key}\n{}",
        pf.dump_text()
    );
    out
}

const SPLIT_HEAD: &str = r#"
    class P { v: number; constructor() { this.v = 1; } }
    class Q { w: number; constructor() { this.w = 2; } }
    const o: any = { a: new P(), b: new P(), c: new P(), d: new Q(), zz: new Q(), "": new Q() };
"#;

/// May `o[piece]` be a `Q` in `body` (a piece outside `a`, `b`, `c`)?
fn split_q(body: &str, sabotage: Option<&str>) -> bool {
    let src = format!("{SPLIT_HEAD}\n{body}");
    let cfg = FactsConfig {
        sabotage: sabotage.map(Into::into),
        ..Default::default()
    };
    let pf = facts_with(&src, cfg);
    receivers(&pf, "v").iter().any(|r| r == "Q")
}

const LOOP: &str = "console.log(o[r].v);";

#[test]
fn split_of_constants_gives_its_pieces() {
    let b = format!("for (const r of 'a.b'.split('.')) {LOOP}");
    assert!(!split_q(&b, None));
    // Indexed reads of the result, the same.
    let b = "const parts = 'a.b'.split('.'); console.log(o[parts[0]].v, o[parts[1]].v);";
    assert!(!split_q(b, None));
}

#[test]
fn split_sabotage_is_seen() {
    // `d` is a Q: with the last piece left out the claim is "no Q".
    let b = format!("for (const r of 'a.d'.split('.')) {LOOP}");
    assert!(split_q(&b, None));
    assert!(
        !split_q(&b, Some("splitconst")),
        "sabotage must change the claim"
    );
}

#[test]
fn split_limit_only_truncates() {
    // Steps 6, 15.c: the pieces without the limit hold every element.
    let b = format!("for (const r of 'a.b.c'.split('.', 2)) {LOOP}");
    assert!(!split_q(&b, None));
    // The limit is not applied: the third piece stays allowed (a superset).
    let b = format!("for (const r of 'a.b.d'.split('.', 2)) {LOOP}");
    assert!(split_q(&b, None));
    let b = format!("for (const r of 'a.b.d'.split('.', process.argv.length)) {LOOP}");
    assert!(split_q(&b, None));
}

#[test]
fn split_empty_separator_and_empty_receiver() {
    // Step 11: the code units.
    let b = format!("for (const r of 'ab'.split('')) {LOOP}");
    assert!(!split_q(&b, None));
    let b = format!("for (const r of 'ad'.split('')) {LOOP}");
    assert!(split_q(&b, None));
    // Step 10: an empty receiver gives [""] for a non-empty separator.
    let b = format!("for (const r of ''.split('.')) {LOOP}");
    assert!(split_q(&b, None));
    // Step 8: no separator gives the receiver itself.
    let b = format!("for (const r of 'a'.split()) {LOOP}");
    assert!(!split_q(&b, None));
    let b = format!("for (const r of 'd'.split()) {LOOP}");
    assert!(split_q(&b, None));
}

#[test]
fn split_non_ascii_is_any_string() {
    // Code units are bytes only for ASCII: no pieces are claimed.
    let b = format!("for (const r of '\u{e4}.b'.split('.')) {LOOP}");
    assert!(split_q(&b, None));
    let b = format!("for (const r of 'a\u{e4}b'.split('\u{e4}')) {LOOP}");
    assert!(split_q(&b, None));
    // A separator that is not a constant: any String too.
    let b = format!("for (const r of 'a.b'.split(process.argv[2])) {LOOP}");
    assert!(split_q(&b, None));
    let b = format!("for (const r of 'a.b'.split(/x/)) {LOOP}");
    assert!(split_q(&b, None));
}

#[test]
fn split_follows_constants_that_arrive_later() {
    // The receiver gains a constant: its pieces are added.
    let b = format!(
        "let s = 'a.b'; if (process.argv.length > 2) s = 'c.d'; for (const r of s.split('.')) {LOOP}"
    );
    assert!(split_q(&b, None));
    let b = format!(
        "let s = 'a.b'; if (process.argv.length > 2) s = 'c.a'; for (const r of s.split('.')) {LOOP}"
    );
    assert!(!split_q(&b, None));
    // The separator gains one: every (receiver, separator) pair.
    let b = format!(
        "let q = '.'; if (process.argv.length > 2) q = ','; for (const r of 'a.b,d'.split(q)) {LOOP}"
    );
    assert!(split_q(&b, None));
    // One call site, receivers from an Array.
    let b = format!(
        "function sp(s: string) {{ return s.split('.'); }} for (const s of ['a.b', 'c.d']) for (const r of sp(s)) {LOOP}"
    );
    assert!(split_q(&b, None));
    let b = format!(
        "function sp(s: string) {{ return s.split('.'); }} for (const s of ['a.b', 'c.a']) for (const r of sp(s)) {LOOP}"
    );
    assert!(!split_q(&b, None));
}

#[test]
fn split_replaced_or_not_the_builtin() {
    // The runtime refuses to replace String.prototype.split (a TypeError):
    // behind the caught store the built-in still runs.
    let b = format!(
        "try {{ (String.prototype as any).split = function () {{ return ['zz']; }}; }} catch (e) {{}} for (const r of 'a.b'.split('.')) {LOOP}"
    );
    assert!(!split_q(&b, None));
    // A receiver that may be an object with its own `split`: its result.
    let b = format!(
        "const s: any = process.argv.length > 2 ? 'a.b' : {{ split() {{ return ['d']; }} }}; for (const r of s.split('.')) {LOOP}"
    );
    assert!(split_q(&b, None));
}

#[test]
fn split_pieces_name_dictionary_keys() {
    // A loop's last piece, returned: a key of an ordinary dictionary.
    let f =
        "function last(c: string) { let r: any; for (const t of c.split('|')) r = t; return r; }";
    let b = format!("{f} for (const c of ['a|b', 'c']) console.log(o[last(c)].v);");
    assert!(!split_q(&b, None));
    assert!(split_q(&b.replace("'c'", "'c|d'"), None));
    // Negative control: the only Q is the last piece.
    let b = b.replace("'c'", "'c|d'");
    assert!(!split_q(&b, Some("splitconst")));
}

#[test]
fn split_of_an_empty_text_by_an_empty_separator_has_no_piece() {
    // Step 9: `[]`; the later `'d'.split('')` still brings its piece.
    let b = format!("for (const s of ['', 'a']) for (const r of s.split('')) {LOOP}");
    assert!(!split_q(&b, None));
    let b = format!("for (const s of ['', 'd']) for (const r of s.split('')) {LOOP}");
    assert!(split_q(&b, None));
}

#[test]
fn split_undefined_separator() {
    // Step 8, the separator given as `undefined`, alone or beside a text.
    let b = format!("for (const r of 'a'.split(undefined as any)) {LOOP}");
    assert!(!split_q(&b, None));
    let pre = "const q: any = process.argv.length > 2 ? undefined : '.';";
    let b = format!("{pre} for (const r of 'b.c'.split(q)) console.log(r in o ? o[r].v : 0);");
    assert!(!split_q(&b, None));
    let b = format!("{pre} for (const r of 'a.d'.split(q)) {LOOP}");
    assert!(split_q(&b, None));
}

#[test]
fn split_by_an_object_with_its_own_method() {
    // Step 2: the result is what `@@split` returns.
    let q = "{ [Symbol.split]() { return ['d']; } } as any";
    let b = format!("for (const r of 'a.b'.split({q})) {LOOP}");
    assert!(split_q(&b, None));
    // ToString of the separator is no String entry of its node.
    let q = "{ toString() { return 'b'; } } as any";
    let b = format!("for (const r of 'abd'.split({q})) {LOOP}");
    assert!(split_q(&b, None));
}
