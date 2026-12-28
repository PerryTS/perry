//! Rule R-HTML-WRAP (`Cons::TextOp`): CreateHTML (ECMA-262 B.2.2.2.1),
//! `normalize` (22.1.3.15) and the trims (22.1.3.32.1) of a primitive String
//! receiver follow its entries: constant by constant, or a known prefix.
//!
//! Each program reads `o[<expr>]` of an object with one class per key: a
//! result the rule does not name is never read.

use super::*;

/// Which of `keys` (at most three) `o[expr]` may read, after `pre`.
fn reads(pre: &str, keys: &[&str], expr: &str, sabotage: Option<&str>) -> Vec<bool> {
    let names = ["A", "B", "C"];
    let fields: Vec<String> = keys
        .iter()
        .zip(names)
        .map(|(k, c)| format!("{k:?}: new {c}()"))
        .collect();
    let src = format!(
        "class A {{ p = 1; }} class B {{ p = 2; }} class C {{ p = 3; }}
        {pre}
        const o: any = {{ {} }};
        const v = o[{expr}];
        console.log(v ? v.p : 0);",
        fields.join(", ")
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..Default::default()
        },
    );
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "p").collect();
    assert!(!sites.is_empty(), "site p\n{}", pf.dump_text());
    names[..keys.len()]
        .iter()
        .map(|c| {
            let want = format!("t.ts:{c}");
            sites.iter().any(|s| s.top || s.receivers.contains(&want))
        })
        .collect()
}

const ANY: &str = "const any: any = String(process.argv[2]);";

#[test]
fn the_primitive_beside_an_object_gives_its_own_text() {
    // h1: the object's own `sub` runs on its own.
    let pre = "const r: any = process.argv.length > 2 ? { sub() { return 'own'; } } : 'abc';";
    let keys = ["<sub>abc</sub>", "own", "<sub>b</sub>"];
    assert_eq!(reads(pre, &keys, "r.sub()", None), [true, true, false]);
    // Negative control: another tag is another text.
    let r = reads(pre, &keys, "r.sub()", Some("htmltag"));
    assert_eq!(r, [false, true, false]);
}

#[test]
fn every_create_html_method_wraps_a_constant() {
    // h2, B.2.2.3 - B.2.2.14.
    for (m, tag) in [
        ("big", "big"),
        ("blink", "blink"),
        ("bold", "b"),
        ("fixed", "tt"),
        ("italics", "i"),
        ("small", "small"),
        ("strike", "strike"),
        ("sub", "sub"),
        ("sup", "sup"),
    ] {
        let key = format!("<{tag}>x</{tag}>");
        let part = format!("<{tag}>x");
        let r = reads("", &[&key, &part, "x"], &format!("'x'.{m}()"), None);
        assert_eq!(r, [true, false, false], "{m}");
    }
    for (m, head) in [
        ("anchor", "a name"),
        ("fontcolor", "font color"),
        ("fontsize", "font size"),
        ("link", "a href"),
    ] {
        let tag = head.split(' ').next().unwrap();
        // The quotes of the value are escaped, those of the string are not.
        let key = format!("<{head}=\"v&quot;&w\">x\"</{tag}>");
        let raw = format!("<{head}=\"v\"&w\">x\"</{tag}>");
        let r = reads("", &[&key, &raw], &format!("'x\"'.{m}('v\"&w')"), None);
        assert_eq!(r, [true, false], "{m}");
        // ToString(undefined).
        let key = format!("<{head}=\"undefined\">x</{tag}>");
        let r = reads("", &[&key, &raw], &format!("'x'.{m}()"), None);
        assert_eq!(r, [true, false], "{m} without a value");
        // An unknown value ends the known text.
        let open = format!("<{head}=\"");
        let cut = format!("<{head}");
        let r = reads(ANY, &[&key, &open, &cut], &format!("'x'.{m}(any)"), None);
        assert_eq!(r, [true, true, false], "{m} with any value");
        // A Number is ToString'd: no String entry of the value's node.
        let key = format!("<{head}=\"7\">x</{tag}>");
        let r = reads("", &[&key, &cut], &format!("'x'.{m}(7 as any)"), None);
        assert_eq!(r, [true, false], "{m} with a Number");
        // A spread may pass nothing.
        let key = format!("<{head}=\"undefined\">x</{tag}>");
        let pre = "const xs: any[] = process.argv.length > 9 ? ['v'] : [];";
        let r = reads(
            pre,
            &[&key, &cut],
            &format!("('x' as any).{m}(...xs)"),
            None,
        );
        assert_eq!(r, [true, false], "{m} with a spread");
    }
}

#[test]
fn a_method_on_its_own_result_ends() {
    // h3.
    let pre = "let s = 'x'; for (let i = 0; i < process.argv.length; i++) { s = s.sub(); }";
    let keys = ["<sub><sub>x</sub></sub>", "x", "toString"];
    assert_eq!(reads(pre, &keys, "s", None), [true, true, false]);
    let pre = "let s = 'x'; for (let i = 0; i < process.argv.length; i++) { s = 'y'.link(s); }";
    let keys = [
        "<a href=\"<a href=&quot;x&quot;>y</a>\">y</a>",
        "x",
        "toString",
    ];
    assert_eq!(reads(pre, &keys, "s", None), [true, true, false]);
}

#[test]
fn only_program_constants_are_wrapped() {
    // The clause that ends the loops above: the text of a constant the
    // solver made is known up to it.
    let keys = ["<sub><sub>x</sub></sub>", "<sub>x", "<sup>x</sup>"];
    let e = "'x'.sub().sub()";
    assert_eq!(reads("", &keys, e, None), [true, true, false]);
    // Negative control: without the clause this one is exact, and the
    // loops never end.
    let r = reads("", &keys, e, Some("htmlrun"));
    assert_eq!(r, [true, false, false]);
}

#[test]
fn a_converted_receiver_is_not_its_string_entries() {
    // h4: ToString(this) of an object, a wrapper or a Number is no String
    // entry of the receiver's node.
    let pre = "const r: any = process.argv.length > 2 ? { toString() { return 'abc'; } } : 'q';";
    let keys = ["<sub>abc</sub>", "<sub>q</sub>", "other"];
    let e = "String.prototype.sub.call(r)";
    assert_eq!(reads(pre, &keys, e, None), [true, true, false]);
    // Negative control: the object's text is lost.
    assert_eq!(reads(pre, &keys, e, Some("textthis")), [false, true, false]);
    let e = "String.prototype.trim.call(r)";
    assert_eq!(reads(pre, &["abc", "q"], e, None), [true, true]);
    let e = "String.prototype.normalize.call(r)";
    assert_eq!(reads(pre, &["abc", "q"], e, None), [true, true]);
    let pre = "const r: any = process.argv.length > 2 ? new String('abc') : 'q';";
    assert_eq!(reads(pre, &keys, "r.sub()", None), [true, true, false]);
    assert_eq!(reads(pre, &["abc", "q"], "r.trim()", None), [true, true]);
    let pre = "const r: any = process.argv.length > 2 ? 5 : 'q';";
    let e = "String.prototype.sub.call(r)";
    let keys = ["<sub>5</sub>", "<sub>q</sub>", "other"];
    assert_eq!(reads(pre, &keys, e, None), [true, true, false]);
    let pre =
        "class T extends String {} const r: any = process.argv.length > 2 ? new T('abc') : 'q';";
    let keys = ["<sub>abc</sub>", "<sub>q</sub>", "other"];
    assert_eq!(reads(pre, &keys, "r.sub()", None)[..2], [true, true]);
}

#[test]
fn any_string_keeps_the_tag() {
    // h5.
    let keys = ["<sub>zz</sub>", "zz", "<sup>zz</sup>"];
    assert_eq!(reads(ANY, &keys, "any.sub()", None), [true, false, false]);
}

#[test]
fn a_wrapped_and_normalized_name_is_a_plain_key() {
    // h6: 25 names beside an object with its own `sub` and `normalize`;
    // the read of an ordinary dictionary under the result meets no member
    // of Object.prototype and no unknown.
    let names: Vec<String> = (0..25).map(|i| format!("'name{i}'")).collect();
    let pre = format!(
        "const node: any = {{ sub(_x: any) {{ return node; }}, normalize() {{ return 'own'; }} }};
        const all: any[] = [node, {}];
        const r: any = all[process.argv.length % 26];",
        names.join(", ")
    );
    let e = "r.sub('w').normalize()";
    let keys = ["<sub>name7</sub>", "own", "<sub>name25</sub>"];
    assert_eq!(reads(&pre, &keys, e, None), [true, true, false]);
    let src = format!(
        "{pre} const d: any = {{ a: 1 }}; const v = d[{e}];
        if (v !== undefined) {{ console.log(v.q); }}"
    );
    let pf = facts(&src);
    let q: Vec<_> = pf.sites.iter().filter(|s| s.key == "q").collect();
    assert!(
        q.iter().all(|s| !s.top && s.receivers.is_empty()),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn normalize_keeps_ascii() {
    for f in ["", "'NFC'", "'NFD'", "'NFKC'", "'NFKD'"] {
        let r = reads("", &["a>b", "b"], &format!("'a>b'.normalize({f})"), None);
        assert_eq!(r, [true, false], "{f}");
    }
    // Any other constant may change.
    let r = reads("", &["\u{e9}", "b"], "'e\\u0301'.normalize()", None);
    assert_eq!(r, [true, true]);
    // `>` composes with the U+0338 that follows it.
    let keys = ["a\u{226f}", "a>1", "b"];
    let e = "('a>' + any).normalize()";
    assert_eq!(reads(ANY, &keys, e, None), [true, true, false]);
    let r = reads(ANY, &keys, e, Some("normkeep"));
    assert_eq!(r, [false, true, false]);
    let r = reads(ANY, &["\u{226f}"], "('>' + any).normalize()", None);
    assert_eq!(r, [true]);
}

#[test]
fn trims_of_constants_and_prefixes() {
    let pre = "const s = '\\ufeff\\u2028 a b\\u00a0\\n';";
    let (all, end, start) = ("a b", "\u{feff}\u{2028} a b", "a b\u{a0}\n");
    for (m, want) in [
        ("trim", [true, false, false]),
        ("trimEnd", [false, true, false]),
        ("trimRight", [false, true, false]),
        ("trimStart", [false, false, true]),
        ("trimLeft", [false, false, true]),
    ] {
        let r = reads(pre, &[all, end, start], &format!("(s as any).{m}()"), None);
        assert_eq!(r, want, "{m}");
    }
    // U+0085 is no ECMAScript white space.
    let r = reads("", &["\u{85}x", "x"], "'\\u0085x '.trim()", None);
    assert_eq!(r, [true, false]);
    let keys = ["ab", "ab  z", "b"];
    let r = reads(ANY, &keys, "('ab  ' + any).trim()", None);
    assert_eq!(r, [true, true, false]);
    let r = reads(ANY, &keys, "('ab  ' + any).trimEnd()", None);
    assert_eq!(r, [true, true, false]);
    let r = reads(ANY, &keys, "('ab  ' + any).trimStart()", None);
    assert_eq!(r, [false, true, false]);
    // A prefix of white space may go whole.
    let r = reads(ANY, &["z"], "('  ' + any).trim()", None);
    assert_eq!(r, [true]);
}
