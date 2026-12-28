//! The callback of a RegExp replace gets (matched, ...captures, position, S,
//! namedCaptures?) (ECMA-262 22.2.6.11 steps 14.i-14.k): the pattern decides
//! how many, so a parameter, a rest element or an `arguments` index past the
//! fifth position holds one of those values, not only undefined. A String
//! search passes exactly three (22.1.3.19 step 11.a).
//! `%IteratorHelperPrototype%.return` (27.1.2.1.2) completes with an
//! iterator result.
use super::*;

fn boxed(body: &str) -> ProgramFacts {
    facts(&format!(
        "class Box {{ v: any; constructor(v: any) {{ this.v = v; }} }}
let seen: any = null;
{body}
console.log(seen);
"
    ))
}

fn objects(pf: &ProgramFacts) -> usize {
    field(tmpl(pf, "Box"), "v").kind.builtin_objs as usize
}

#[test]
fn a_position_past_the_fifth_may_be_the_groups_object() {
    for cb in [
        "(m: any, a: any, b: any, c: any, o: any, s: any, g: any) => { seen = new Box(g); return m; }",
        "function (m: any, ...r: any[]) { seen = new Box(r[5]); return m; }",
        "function () { seen = new Box(arguments[6]); return \"\"; }",
    ] {
        let pf = boxed(&format!("\"abc\".replace(/(a)(b)(?<c>c)/, ({cb}) as any);"));
        assert!(objects(&pf) > 0, "{cb}\n{}", pf.dump_text());
    }
}

/// Negative control: without a group name no position holds an object, and a
/// String search passes nothing past the third.
#[test]
fn no_group_name_no_object_past_the_fifth() {
    for p in ["/(a)(b)(c)/", "\"abc\""] {
        let pf = boxed(&format!(
            "\"abc\".replace({p}, ((m: any, a: any, b: any, c: any, o: any, s: any, g: any) => {{ seen = new Box(g); return m; }}) as any);"
        ));
        assert_eq!(objects(&pf), 0, "{p}\n{}", pf.dump_text());
        assert!(!field(tmpl(&pf, "Box"), "v").kind.top, "{p}");
    }
}

#[test]
fn return_of_an_iterator_helper_gives_an_iterator_result() {
    let pf =
        boxed("const h: any = [1, 2].values().map((x: any) => x); seen = new Box(h.return());");
    assert!(objects(&pf) > 0, "{}", pf.dump_text());
}

/// Negative control: an Array Iterator has no `return`; the call throws.
#[test]
fn an_array_iterator_has_no_return() {
    let pf = boxed("const h: any = [1, 2].values(); try { seen = new Box(h.return()); } catch {}");
    assert!(!pf.templates.iter().any(|t| {
        t.display.ends_with(":Box")
            && t.fields
                .iter()
                .any(|f| f.key == "v" && f.kind.builtin_objs > 0)
    }));
}
