//! The accessor functions of host prototypes in an own-property descriptor:
//! `Object.getOwnPropertyDescriptor(P, k).get` (and `.set`) of a prototype
//! the realm declares is the declared accessor function, for every way the
//! program reaches `P` (a module export's `prototype`, a global's, the
//! [[Prototype]] of a host object). The model answered `undefined` where the
//! declaration was wrong (`BroadcastChannel.prototype.name` a data property,
//! `Worker.prototype`'s getters undeclared), was not found
//! (`Iterator.prototype` is `%IteratorPrototype%`), or the host object's
//! [[Prototype]] was taken to be `Object.prototype`
//! (`node:crypto.webcrypto`'s is `Crypto.prototype`); `typeof` then decided
//! the function arm dead.
use super::*;

/// (may be unknown, the objects) the field `hit` of the holder can hold.
fn hit(head: &str) -> (bool, usize) {
    let src = format!(
        r#"{head}
const holder: any = {{ hit: null }};
function probe() {{ if (typeof part === "function") {{ holder.hit = {{ h: 1 }}; }} }}
probe();
console.log(holder.hit);
"#
    );
    let pf = facts(&src);
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == "hit")
        .collect();
    assert!(!fs.is_empty(), "no field hit\n{}", pf.dump_text());
    (fs[0].kind.top, fs[0].kind.objs.len())
}

fn part_of(imports: &str, holder: &str, key: &str, part: &str) -> String {
    format!(
        "{imports}\nconst h: any = {holder};\nconst part: any = Object.getOwnPropertyDescriptor(h, \"{key}\")?.{part};"
    )
}

#[test]
fn a_declared_host_accessor_gives_its_function() {
    let worker = "import { Worker as X } from \"node:worker_threads\";";
    let mut failures = Vec::new();
    for (imports, holder, key, part) in [
        (
            "import { BroadcastChannel as X } from \"node:worker_threads\";",
            "(X as any).prototype",
            "name",
            "get",
        ),
        ("", "(BroadcastChannel as any).prototype", "name", "get"),
        (worker, "(X as any).prototype", "threadId", "get"),
        (worker, "(X as any).prototype", "threadName", "get"),
        (worker, "(X as any).prototype", "resourceLimits", "get"),
        ("", "(Iterator as any).prototype", "constructor", "get"),
        ("", "(Iterator as any).prototype", "constructor", "set"),
        (
            "import { webcrypto as X } from \"node:crypto\";",
            "Object.getPrototypeOf(X as any)",
            "subtle",
            "get",
        ),
        (
            "import { allowedNodeEnvironmentFlags as X } from \"node:process\";",
            "Object.getPrototypeOf(Object.getPrototypeOf(X as any))",
            "size",
            "get",
        ),
        ("", "Map.prototype", "size", "get"),
    ] {
        let (top, n) = hit(&part_of(imports, holder, key, part));
        if !top && n == 0 {
            failures.push(format!("{holder} {key} {part}"));
        }
    }
    assert!(
        failures.is_empty(),
        "the function arm is dead for: {failures:?}"
    );
}

/// Controls: a data property's descriptor has no `get`, an accessor without
/// a setter no `set`, and a key the prototype does not own no descriptor.
#[test]
fn a_data_property_or_an_absent_part_gives_no_function() {
    let mut failures = Vec::new();
    for (imports, holder, key, part) in [
        ("", "Map.prototype", "clear", "get"),
        ("", "Map.prototype", "size", "set"),
        ("", "(BroadcastChannel as any).prototype", "close", "get"),
        ("", "(BroadcastChannel as any).prototype", "name", "set"),
        (
            "import { Worker as X } from \"node:worker_threads\";",
            "(X as any).prototype",
            "threadId",
            "set",
        ),
        ("", "(Iterator as any).prototype", "map", "get"),
    ] {
        let (top, n) = hit(&part_of(imports, holder, key, part));
        if top || n != 0 {
            failures.push(format!("{holder} {key} {part}"));
        }
    }
    assert!(
        failures.is_empty(),
        "the function arm is live for: {failures:?}"
    );
}

/// The [[Prototype]] of a host object is the prototype its realm
/// declaration names, never only `Object.prototype`.
#[test]
fn a_host_object_prototype_is_its_declared_prototype() {
    let (top, n) = hit(r#"import { webcrypto } from "node:crypto";
const proto: any = Object.getPrototypeOf(webcrypto as any);
const part: any = proto.getRandomValues;"#);
    assert!(
        top || n != 0,
        "Crypto.prototype.getRandomValues is a function"
    );
}
