//! An accessor verdict needs the accessor to be there whenever the read or
//! the store can run (`derive::site::accessor::accessor_present`): a class
//! body or an object literal made it with the object; a later
//! `Object.defineProperty` did not. `PERRY_FACTS_SABOTAGE=accborn` takes all.
use super::*;

fn verdicts(src: &str, sabotage: &str, key: &str, stores: bool) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "a.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "a", "a.ts").expect("lowers");
    let vars = [("PERRY_FACTS_SABOTAGE", sabotage)];
    crate::provenance::with_env(&vars, || {
        let cfg = FactsConfig::default();
        let pf = crate::compute(&[("a.ts".to_string(), &hir)], &cfg);
        let v: Vec<String> = (pf.sites.iter())
            .filter(|s| s.key == key && s.access.is_store() == stores)
            .map(|s| format!("{:?}", s.verdict))
            .collect();
        assert!(!v.is_empty(), "no site of .{key} in\n{src}");
        v
    })
}

/// Every read (store) of `x` is the accessor's when `want`, none is otherwise.
#[track_caller]
fn all(src: &str, sabotage: &str, stores: bool, want: bool) {
    let accessor = if stores { "AccessorSet" } else { "AccessorGet" };
    let v = verdicts(src, sabotage, "x", stores);
    let ok = match want {
        true => v.iter().all(|v| v == accessor),
        false => v.iter().all(|v| v != accessor),
    };
    assert!(ok, "want {want}, control {sabotage:?}: {v:?} in\n{src}");
}

const READ: &str = "function f(o: any) { return o.x; }
     console.log(f(new P()));";
const WRITE: &str = "function f(o: any) { o.x = 5; return o.n; }
     console.log(f(new P()));";

#[test]
fn the_class_bodys_accessors_are_there() {
    let class = "class P { n = 1; get x() { return this.n; } set x(v) { this.n = v; } }";
    all(&format!("{class}\n{READ}"), "", false, true);
    all(&format!("{class}\n{WRITE}"), "", true, true);
}

#[test]
fn a_later_define_is_not_there_from_the_start() {
    let get = format!(
        "class P {{ n = 1; }}
         {READ}
         Object.defineProperty(P.prototype, 'x', {{ get: function () {{ return this.n; }} }});"
    );
    all(&get, "", false, false);
    all(&get, "accborn", false, true);
    let set = format!(
        "class P {{ n = 1; }}
         {WRITE}
         Object.defineProperty(P.prototype, 'x', {{
           get: function () {{ return this.n; }}, set: function (v) {{ this.n = v; }}
         }});"
    );
    all(&set, "", true, false);
    all(&set, "accborn", true, true);
}

/// The setter of the class body is no getter: the read waits for the define.
#[test]
fn each_half_counts_for_itself() {
    let src = format!(
        "class P {{ n = 1; set x(v) {{ this.n = v; }} }}
         {READ}
         Object.defineProperty(P.prototype, 'x', {{ get: function () {{ return this.n; }} }});"
    );
    all(&src, "", false, false);
}
