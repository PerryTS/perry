//! Rule COPY-LEN (`Model::arr_copy_len`): a copy of an Array's indices is
//! born with the source's length when the call runs: `slice()` (ECMA-262
//! 23.1.3.28: `count` = `len`) and `map` (23.1.3.21: ArraySpeciesCreate(O,
//! len), an element at each index O has, its holes carried over). A read
//! below that length reads an element or a hole, never past the end.

use super::*;

const CLASSES: &str = "class A { a = 1; } class B { b = 2; }";
const UNDEF: &str = "primitive:undefined (TypeError)";

/// Every site of `key` has no ⊤; `undef`: whether each holds `undefined`.
fn reads(pf: &ProgramFacts, key: &str, class: &str, undef: bool) {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!sites.is_empty(), "site {key}\n{}", pf.dump_text());
    for s in sites {
        let want_class = format!("t.ts:{class}");
        assert!(
            !s.top
                && s.receivers.contains(&want_class)
                && s.receivers.iter().any(|r| r == UNDEF) == undef,
            "{key}: {:?} top={} want {class} undefined={undef}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

fn sabotage(name: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(name.into()),
        ..Default::default()
    }
}

fn past_the_end(copy: &str) -> String {
    format!(
        "{CLASSES}
        const s = [new A()]; const c = s.{copy};
        console.log(c[1].a);"
    )
}

#[test]
fn a_copy_is_born_with_its_source_length() {
    let pf = facts(&format!(
        "{CLASSES}
        const s = [new A()]; const c = s.slice(); const m = s.map((x) => x);
        console.log(c[0].a, m[0].a);"
    ));
    reads(&pf, "a", "A", false);
}

#[test]
fn a_read_at_the_copied_length_keeps_undefined() {
    reads(&facts(&past_the_end("map((x) => x)")), "a", "A", true);
    // A `slice` keeps positions too (rule R-SLICE-POS): `undefined` alone.
    let pf = facts(&past_the_end("slice()"));
    let s = site(&pf, "a");
    assert!(matches!(s.verdict, Verdict::Throws), "{s:?}");
}

/// Negative control `copylen`: a copy born one longer reads index 1 as an
/// element.
#[test]
fn the_negative_control_copies_one_more_index() {
    let wrong = |copy: &str| facts_with(&past_the_end(copy), sabotage("copylen"));
    reads(&wrong("map((x) => x)"), "a", "A", false);
    // No element and no `undefined` at index 1 of the `slice`.
    let pf = wrong("slice()");
    let s = site(&pf, "a");
    assert!(matches!(s.verdict, Verdict::Dead), "{s:?}");
}

/// The source grew before the copy: the copy's length is at least the
/// source's birth length, and may be more.
#[test]
fn a_copy_of_a_grown_source_keeps_its_floor() {
    let pf = facts(&format!(
        "{CLASSES}
        const s = [new A()]; s.push(new A()); const c = s.slice();
        console.log(c[0].a);
        console.log(c[1].b);"
    ));
    reads(&pf, "a", "A", false);
    let b: Vec<_> = pf.sites.iter().filter(|s| s.key == "b").collect();
    assert!(
        b.iter().all(|s| s.receivers.iter().any(|r| r == UNDEF)),
        "{:?}\n{}",
        b.iter().map(|s| &s.receivers).collect::<Vec<_>>(),
        pf.dump_text()
    );
}

/// Two sources of one copy: its floor is the shorter source's.
#[test]
fn a_copy_of_two_sources_keeps_the_shorter_floor() {
    let pf = facts(&format!(
        "{CLASSES}
        const s = Math.random() < 0.5 ? [new A(), new A()] : [new A()];
        const c = s.slice();
        console.log(c[1].a);"
    ));
    reads(&pf, "a", "A", true);
}

fn holes() -> String {
    format!(
        "{CLASSES}
        const s: any[] = new Array(2); s[1] = new A();
        const m = s.map(() => new B());
        console.log(m[0].b);"
    )
}

/// `map` skips the source's holes (HasProperty, 23.1.3.21 step 7.b): the
/// result has a hole there.
#[test]
fn a_map_keeps_its_source_holes() {
    reads(&facts(&holes()), "b", "B", true);
}

/// Negative control `copyholes`: the result takes none of the holes.
#[test]
fn the_negative_control_drops_the_source_holes() {
    reads(
        &facts_with(&holes(), sabotage("copyholes")),
        "b",
        "B",
        false,
    );
}

/// The binding `name` of a program that grows its source after the copy:
/// when it is a plain Array, its length is not a point (it follows the
/// source's `[0, n]`): floor 0, not fixed.
fn grows(src: &str, name: &str) {
    let reps = super::array_reps::reps_with(src, FactsConfig::default());
    match reps.get(name) {
        Some(crate::bindings::Rep::Arr(a)) => assert!(
            a.floor == 0 && !a.fixed,
            "{name}: {a:?}: the copy's length was frozen at the source's interval of the copy site"
        ),
        Some(_) => {}
        None => panic!("no binding {name} in {reps:?}"),
    }
}

/// Every site of `key` is live and reads `class` (no ⊤): a loop body the
/// copy's length bounds runs.
fn live(pf: &ProgramFacts, key: &str, class: &str) {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!sites.is_empty(), "site {key}\n{}", pf.dump_text());
    let want = format!("t.ts:{class}");
    for s in sites {
        assert!(
            !s.top && s.receivers.contains(&want),
            "{key}: {:?} top={} want {class}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// A source returned by one function, pushed by a second and copied in a
/// third: the copy's length covers the push (`Cons::CopyLen`).
#[test]
fn a_copy_follows_its_source_growing_later() {
    let src = format!(
        "{CLASSES}
        function make(): A[] {{ const xs: A[] = []; return xs; }}
        function copy(v: A[]): A[] {{ return v.slice(); }}
        function fill(v: A[]) {{ v.push(new A()); }}
        const s = make();
        fill(s);
        const c = copy(s);
        for (let i = 0; i < c.length; i++) console.log(c[i].a);"
    );
    live(&facts(&src), "a", "A");
    grows(&src, "c");
}

/// Probe IB1's shape: the source is pushed in a loop of the function that
/// returns it, and the copy is made of the call's result, so the source's
/// length grows AFTER the copy's site is solved. The rule on the source's
/// length node (`Cons::CopyLen`) carries that growth to the copy. An edge
/// into the copy's length node carried no interval (a length node is
/// ruled): the copy stayed `[0, 0]` and fixed, the loop it bounds was dead
/// (red on the edge: `c` floor 0, fixed).
#[test]
fn a_copy_of_a_returned_array_follows_its_growth() {
    let src = format!(
        "{CLASSES}
        function make(n: number): A[] {{
          const src: A[] = [];
          for (let k = 0; k < n; k++) src.push(new A());
          return src;
        }}
        function run(n: number) {{
          const c = make(n).slice();
          for (let i = 0; i < c.length; i++) console.log(c[i].a);
        }}
        run(4);"
    );
    live(&facts(&src), "a", "A");
    grows(&src, "c");
}
