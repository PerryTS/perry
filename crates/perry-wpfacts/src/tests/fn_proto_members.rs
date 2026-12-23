// FNPROTO1 (2026-11-29): a read or call on a program function value (or a
// bound function whose root target is one) of a key its own keys lack.
// Such a function is born with %Function.prototype% as its [[Prototype]]
// (10.2.3 OrdinaryFunctionCreate) and owns `length`, `name` and, for a
// constructor, `prototype`; a bound function owns `length` and `name` and
// takes its target's [[Prototype]] (10.4.1.3). `f.bind( this )`,
// `f.call( x )`, `f.apply( x, a )` read the realm's Function.prototype
// method; a key neither the function nor its chain holds reads `undefined`.
// A program store of the key onto the function or onto Function.prototype,
// or a prototype change, keeps the site unproven.
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let list: Vec<(String, &Module)> = vec![(path, &hir)];
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn sites(pf: &crate::ProgramFacts, key: &str) -> Vec<String> {
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    pf.sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && !s.access.is_store())
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect()
}

fn proven(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|x| !x.starts_with("No("))
}

const F: &str = "function f(x: number) { return x + 1; }\n";

/// Node prints `3 4 2 true`.
#[test]
fn function_prototype_methods_on_a_program_function_are_proven() {
    let pf = facts(&format!(
        "{F}const g = f.bind(null, 1);\nconsole.log(f.call(null, 2), f.apply(null, [3]), g(), f.toString().length > 0);\n"
    ));
    for key in ["bind", "call", "apply", "toString"] {
        let v = sites(&pf, key);
        assert!(proven(&v), "{key}: {v:?}");
    }
}

/// The OrbitControls shape: a method bound in the constructor. Node prints `1`.
#[test]
fn bind_of_a_method_in_the_constructor_is_proven() {
    let pf = facts(
        "class C {\n  n = 1;\n  constructor() { this.onX = this.onX.bind(this); }\n  onX(): number { return this.n; }\n}\nconst c = new C();\nconst h = c.onX;\nconsole.log(h());\n",
    );
    let v = sites(&pf, "bind");
    assert!(proven(&v), "{v:?}");
}

/// A bound function's chain is its target's: `call` is Function.prototype's,
/// `handleEvent` is absent (`undefined`). Node prints `3 undefined`.
#[test]
fn a_bound_program_function_reads_its_targets_chain() {
    let pf = facts(&format!(
        "{F}const b: any = f.bind(null);\nconsole.log(b.call(null, 2), b.handleEvent);\n"
    ));
    for key in ["call", "handleEvent"] {
        let v = sites(&pf, key);
        assert!(proven(&v), "{key}: {v:?}");
    }
}

/// KEEP: a program store of `call` onto the function itself.
#[test]
fn an_own_call_stored_on_the_function_stays_unproven() {
    let pf = facts(&format!(
        "{F}(f as any).call = function () {{ return 0; }};\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: a stored `undefined` is an own `call` too: the read ends at it
/// (10.1.8.1 step 2) and is not Function.prototype's. Node throws a TypeError
/// for each of these calls.
#[test]
fn an_own_call_that_is_undefined_is_not_the_intrinsic() {
    let define = "Object.defineProperty(f, \"call\", { get() { return undefined; } });";
    for own in ["(f as any).call = undefined;", define] {
        let pf = facts(&format!("{F}{own}\nconsole.log(f.call(null, 2));\n"));
        let v = sites(&pf, "call");
        assert!(
            !v.is_empty() && v.iter().all(|x| !x.starts_with("NativeMember")),
            "{own} {v:?}"
        );
    }
    let pf = facts(
        "const h: any = Object.prototype.hasOwnProperty;\nh.call = undefined;\nconsole.log(h.call({ a: 1 }, \"a\"));\n",
    );
    assert!(crate::has_own_calls_of(&pf, 0).is_empty());
}

/// KEEP: a program store of `call` onto Function.prototype.
#[test]
fn a_store_onto_function_prototype_stays_unproven() {
    let pf = facts(&format!(
        "{F}(Function.prototype as any).call = function () {{ return 0; }};\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: the function's prototype replaced.
#[test]
fn a_replaced_prototype_stays_unproven() {
    let pf = facts(&format!(
        "{F}Object.setPrototypeOf(f, {{ call() {{ return 0; }} }});\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: an async function is born with %AsyncFunction.prototype%, not
/// Function.prototype; this rule does not decide it.
#[test]
fn an_async_function_is_not_decided_here() {
    let pf = facts("async function af() { return 1; }\nconsole.log((af as any).handleEvent);\n");
    assert!(!proven(&sites(&pf, "handleEvent")));
}

/// `Reflect.apply` is a realm intrinsic named `apply`, not
/// %Function.prototype%'s: its site is a proven native member and no proven
/// function member. A constructor inherits `Function.prototype`'s.
#[test]
fn reflect_apply_is_no_function_prototype_member() {
    let src = "const R: any = Reflect;\nconst A: any = Array;\nfunction f(...a: any[]) { return a.length; }\nconsole.log(R.apply(f, null, [1, 2]));\nconsole.log(A.apply(null, [1, 2]).length);\nconsole.log(A.call(null, 1, 2).length);\n";
    let pf = facts(src);
    // SWC offsets count from 1; a member call's is its property token's.
    let proven = |set: &std::collections::BTreeSet<u32>, callee: &str| {
        let at = src.find(callee).expect("callee") as u32 + 3;
        set.contains(&at)
    };
    let native = crate::native_member_calls_of(&pf, 0, true);
    let function = crate::function_member_calls_of(&pf, 0, true);
    for callee in ["R.apply", "A.apply", "A.call"] {
        assert!(proven(&native, callee), "{callee}: {native:?}");
    }
    assert!(!proven(&function, "R.apply"), "{function:?}");
    assert!(proven(&function, "A.apply"), "{function:?}");
    assert!(proven(&function, "A.call"), "{function:?}");
    assert!(function.is_subset(&native));
}

/// The `call` / `apply` sites of `src` whose callee text is `callee`, as
/// (proven native member, proven `Function.prototype` member).
fn certified(src: &str, callee: &str) -> (bool, bool) {
    let pf = facts(src);
    let dot = src.rfind(callee).expect("callee") + callee.rfind('.').expect("member");
    // SWC offsets count from 1; a member call's is its property token's.
    let at = dot as u32 + 2;
    assert!(
        pf.sites.iter().any(|s| s.byte_offset == at && s.is_call),
        "no call site at {callee}"
    );
    (
        crate::native_member_calls_of(&pf, 0, true).contains(&at),
        crate::function_member_calls_of(&pf, 0, true).contains(&at),
    )
}

const ADD: &str = "function add(a: any, b: any) { return a + b; }\nfunction f() { return 0; }\nconst h: any = f;\nclass K { static x = 1; }\nconst k: any = K;\nconst A: any = Array;\nconst T: any = TypeError;\n";

/// The plain constructor sites the certificate is for.
#[test]
fn a_builtin_constructors_call_and_apply_are_certified() {
    for callee in ["A.call", "A.apply", "T.call", "T.apply"] {
        let src = format!("{ADD}console.log({callee}(null, [1]));\n");
        assert_eq!(certified(&src, callee), (true, true), "{callee}");
    }
}

/// A receiver relinked to `Reflect` reads `Reflect.apply` (10.1.8.1), a realm
/// intrinsic but not `Function.prototype`'s. Node prints `3` for each.
#[test]
fn a_relinked_receiver_is_not_certified() {
    for (relink, callee) in [
        ("Object.setPrototypeOf(f, Reflect);", "h.apply"),
        ("h.__proto__ = Reflect;", "h.apply"),
        ("Object.setPrototypeOf(K, Reflect);", "k.apply"),
        (
            "Object.setPrototypeOf(f, Reflect); const b: any = f.bind(null);",
            "b.apply",
        ),
        ("Object.setPrototypeOf(A, Reflect);", "A.apply"),
        ("Object.setPrototypeOf(T, Reflect);", "T.apply"),
        ("Object.setPrototypeOf(Error, Reflect);", "T.apply"),
    ] {
        let src = format!("{ADD}{relink}\nconsole.log({callee}(add, null, [1, 2]));\n");
        assert!(!certified(&src, callee).1, "{relink} {callee}");
    }
}

/// An own `apply` that is `Reflect.apply`. Node prints `3` for each.
#[test]
fn an_own_reflect_apply_is_not_certified() {
    for (own, callee) in [
        ("h.apply = Reflect.apply;", "h.apply"),
        (
            "Object.defineProperty(f, \"apply\", { value: Reflect.apply });",
            "h.apply",
        ),
        (
            "class S { static apply = Reflect.apply; }\nconst s: any = S;",
            "s.apply",
        ),
        ("A.apply = Reflect.apply;", "A.apply"),
        (
            "Object.defineProperty(A, \"apply\", { value: Reflect.apply });",
            "A.apply",
        ),
        ("(Error as any).apply = Reflect.apply;", "T.apply"),
        (
            "Object.defineProperty(Error, \"apply\", { value: Reflect.apply });",
            "T.apply",
        ),
    ] {
        let src = format!("{ADD}{own}\nconsole.log({callee}(add, null, [1, 2]));\n");
        assert!(!certified(&src, callee).1, "{own} {callee}");
    }
}

/// One site, a constructor or a function beside `Reflect`.
#[test]
fn mixed_receivers_with_reflect_are_not_certified() {
    for other in ["Array", "add"] {
        let src = format!(
            "{ADD}function go(r: any, ...a: any[]) {{ return r.apply(a[0], a[1], a[2]); }}\nconsole.log(go({other}, null, [1, 2]));\nconsole.log(go(Reflect, add, null, [3, 4]));\n"
        );
        assert!(!certified(&src, "r.apply").1, "{other}");
    }
}

/// A program function's inherited `call` / `apply` is decided per kind, never
/// as a native member: the certificate holds no function value.
#[test]
fn a_function_values_call_and_apply_are_not_native_member_sites() {
    for (made, callee) in [
        ("", "h.call"),
        ("", "h.apply"),
        ("const b: any = f.bind(null);", "b.call"),
        ("const m: any = Math.max;", "m.apply"),
        ("", "k.call"),
    ] {
        let src = format!("{ADD}{made}\nconsole.log({callee}(null, [1]));\n");
        assert_eq!(certified(&src, callee), (false, false), "{made} {callee}");
    }
}

/// The realm's member of a builtin constructor is read only while no store
/// replaced it, on the constructor or, for an inherited key, on its parent
/// (10.1.8.1). Node prints the replacement's result for each.
#[test]
fn a_replaced_static_is_not_the_realms() {
    let table = [
        ("", "A.from", true),
        ("A.from = add;", "A.from", false),
        (
            "Object.defineProperty(A, \"from\", { value: add });",
            "A.from",
            false,
        ),
        ("A[process.argv[2]] = add;", "A.from", false),
        ("A[process.argv[2]] = add;", "A.apply", false),
        ("(Error as any)[process.argv[2]] = add;", "T.apply", false),
        ("", "T.captureStackTrace", true),
        (
            "(Error as any).captureStackTrace = add;",
            "T.captureStackTrace",
            false,
        ),
        ("A.from = 5;", "A.from", false),
        ("A.from = undefined;", "A.from", false),
        ("A[process.argv[2]] = 5;", "A.from", false),
        ("A[\"fr\" + process.argv[2]] = 5;", "A.from", false),
        ("A[\"zz\" + process.argv[2]] = 5;", "A.from", true),
        ("Object.assign(A, { from: 5 });", "A.from", false),
        ("Reflect.set(A, process.argv[2], 5);", "A.from", false),
        (
            "Object.defineProperty(A, process.argv[2], { get: () => add });",
            "A.from",
            false,
        ),
        (
            "A.__defineGetter__(process.argv[2], () => add);",
            "A.from",
            false,
        ),
        ("A.other = 5;", "A.from", true),
        ("Object.freeze(A);", "A.from", true),
        ("delete A.metadata;", "A.from", true),
        ("delete A.from;", "A.from", false),
        ("delete A[process.argv[2]];", "A.from", false),
        ("delete A.metadata; A.from = undefined;", "A.from", false),
    ];
    for (store, callee, want) in table {
        let src = format!("{ADD}{store}\nconsole.log({callee}([1], null));\n");
        assert_eq!(certified(&src, callee).0, want, "{store} {callee}");
    }
}

/// A constructor's own constant refuses a store (23.2.6.1); V8's
/// `Error.stackTraceLimit` takes it, and the realm reads it.
#[test]
fn a_store_on_a_constant_static_changes_nothing() {
    let pf = facts(
        "const F: any = Float32Array;\ntry { F.BYTES_PER_ELEMENT = 9; } catch {}\nconsole.log(F.BYTES_PER_ELEMENT);\nconst E: any = Error;\nE.stackTraceLimit = 5;\nconsole.log(E.stackTraceLimit);\n",
    );
    let constant = sites(&pf, "BYTES_PER_ELEMENT");
    assert!(
        constant.iter().all(|v| v.starts_with("NativeMember")) && !constant.is_empty(),
        "{constant:?}"
    );
    let limit = sites(&pf, "stackTraceLimit");
    assert!(
        !limit.iter().any(|v| v.starts_with("NativeMember")),
        "{limit:?}"
    );
}

/// A key deleted from a builtin constructor reads `undefined` or the chain's
/// member beside the value stored before, never that value alone.
#[test]
fn a_key_deleted_from_a_constructor_may_be_absent() {
    let pf = facts(
        "class B { k = 1; }\nconst A: any = Array;\nA.extra = new B();\ndelete A.extra;\nconst v = A.extra;\nconsole.log(v.k);\n",
    );
    let v = sites(&pf, "k");
    assert!(
        !v.is_empty() && v.iter().all(|x| x.contains("undefined")),
        "{v:?}"
    );
}
