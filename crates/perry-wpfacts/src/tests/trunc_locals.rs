//! TRUNC-ONLY locals (`trunc_locals`, NXETAG1): a Number local whose every
//! read is truncated through an exact `+ - *` path takes I32 and is listed
//! for the driver's `| 0` rewrite; any other read, a path past 2^53 or a
//! write the rewrite cannot reach keeps it F64.

use std::collections::{BTreeSet, HashMap};

use crate::bindings::Rep;

/// `(admitted names, name -> rep)` for the locals of `t.ts`.
fn trunc(src: &str) -> (BTreeSet<String>, HashMap<String, Rep>) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &Default::default());
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let text = format!("{hir:?}");
    let mut names: HashMap<u32, String> = HashMap::new();
    for pat in ["Let { id: ", "Param { id: "] {
        let mut rest = text.as_str();
        while let Some(i) = rest.find(pat) {
            rest = &rest[i + pat.len()..];
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let (Ok(id), Some(j)) = (num.parse::<u32>(), rest.find("name: \"")) {
                let name: String = rest[j + 7..].chars().take_while(|c| *c != '"').collect();
                names.entry(id).or_insert(name);
            }
        }
    }
    let admitted = mb
        .trunc_locals
        .iter()
        .filter_map(|id| names.get(id).cloned())
        .collect();
    let mut reps = HashMap::new();
    for (id, b) in &mb.locals {
        if let Some(name) = names.get(id) {
            reps.entry(name.clone()).or_insert(b.rep);
        }
    }
    (admitted, reps)
}

/// The ETag mixer shape: `e` is a full int32 (its source may be anything),
/// `d = 435 * e` reaches 2^40, `h` passes 2^31; both are read only by
/// `>>>`, `&` and their own `+` writes. `body` goes at the end of the loop,
/// `ret` is the returned expression.
fn mixer(body: &str, ret: &str) -> String {
    format!(
        "function mix(x: any, n: number): number {{\n\
           let e = x | 0, d = 0, h = 0, k = 0, y = 0;\n\
           for (let i = 0; i < n; i++) {{\n\
             d = 435 * e;\n\
             h = 435 * (d & 65535);\n\
             h = h + (e << 8);\n\
             k = (k + (h >>> 16)) & 65535;\n\
             e = 65535 & d;\n\
             {body}\n\
           }}\n\
           return {ret};\n\
         }}\n\
         console.log(mix(7, 3), mix(\"x\", 2), mix({{ valueOf() {{ return 2 ** 40; }} }}, 4));"
    )
}

#[test]
fn reads_only_by_truncation_admit_the_mixer_locals() {
    let (t, reps) = trunc(&mixer("", "k + e"));
    assert_eq!(
        t,
        BTreeSet::from(["d".to_string(), "h".to_string()]),
        "{reps:?}"
    );
    assert_eq!(reps["d"], Rep::I32, "{reps:?}");
    assert_eq!(reps["h"], Rep::I32, "{reps:?}");
    assert_eq!(reps["e"], Rep::I32, "{reps:?}");
}

#[test]
fn an_untruncated_read_keeps_the_double() {
    // A returned, compared, concatenated or `%`-reduced value is observed whole.
    for (body, ret, kept) in [
        ("", "k + h", "h"),
        ("if (d < 5) { k = 1; }", "k", "d"),
        ("y = (\"\" + h).length;", "y", "h"),
        ("y = (d % 7) & 3;", "y", "d"),
        ("y = (h / 2) | 0;", "y", "h"),
    ] {
        let (t, _) = trunc(&mixer(body, ret));
        assert!(!t.contains(kept), "{body} / {ret}: {t:?}");
        assert!(t.len() <= 1, "{body} / {ret}: {t:?}");
    }
}

#[test]
fn a_path_past_two_to_the_53_keeps_the_double() {
    // d < 2^40: d * 4096 < 2^52 is exact, d * 16384 may pass 2^53 and round.
    let (t, _) = trunc(&mixer("y = (d * 4096) & 255;", "k + y"));
    assert!(t.contains("d"), "{t:?}");
    let (t, _) = trunc(&mixer("y = (d * 16384) & 255;", "k + y"));
    assert!(!t.contains("d"), "{t:?}");
}

#[test]
fn a_write_the_rewrite_cannot_reach_or_a_used_write_keeps_the_double() {
    for (body, kept) in [
        ("h++;", "h"),
        ("y = (d = d * 1) & 1;", "d"),
        ("const f = () => h & 1; y = f();", "h"),
        ("const g = () => { d = 0; }; g();", "d"),
    ] {
        let (t, _) = trunc(&mixer(body, "k + y"));
        assert!(!t.contains(kept), "{body}: {t:?}");
    }
}

#[test]
fn a_read_that_sees_the_whole_value_keeps_the_double() {
    // `typeof`, a strict compare with a non-int32, a call argument, a
    // logged value, a direct eval (its accessors capture the local), an
    // array element and a property store all observe more than the residue.
    for (body, kept) in [
        ("y = typeof d === \"number\" ? 1 : 0;", "d"),
        ("if (h === 4294967295) { k = 1; }", "h"),
        ("if (d !== 0.5) { k = 2; }", "d"),
        ("y = Math.abs(h) & 1;", "h"),
        ("console.log(d);", "d"),
        ("y = eval(String(x)) & 1;", "h"),
        ("y = [d][0] & 1;", "d"),
        ("x.p = h;", "h"),
    ] {
        let (t, _) = trunc(&mixer(body, "k + y"));
        assert!(!t.contains(kept), "{body}: {t:?}");
    }
}
