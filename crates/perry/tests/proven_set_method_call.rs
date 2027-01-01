//! POLYCALL2: a method call whose receiver the whole-program facts prove one of
//! a few classes, each resolving the key to the method its class (or an
//! ancestor) declares (`SiteFacts::class_targets`), is a switch on the
//! receiver's class id with one direct call per body, also for classes declared
//! inside a bundler module wrapper (no static prototype shape). Expected output
//! is node's (v26.8.1) for the same source.
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PERRY_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
        .parent()
        .expect("Perry binary directory")
        .to_path_buf()
}

/// Compile and run `src`; the `# proven_set_method_call` report lines of key
/// `m` and the program's stdout.
fn compile_and_run(name: &str, src: &str) -> (Vec<String>, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(format!("{name}.ts"));
    let out = dir.path().join(name);
    std::fs::write(&path, src).expect("write source");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .arg("compile")
        .arg(&path)
        .arg("-o")
        .arg(&out)
        .current_dir(dir.path())
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .env("PERRY_WORKSPACE_ROOT", workspace_root())
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_FACTS_REPORT", "1")
        .env_remove("PERRY_FACTS_EXPLAIN")
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&compile.stderr).into_owned();
    assert!(
        compile.status.success(),
        "compile failed\nstderr:\n{stderr}"
    );
    let report = stderr
        .lines()
        .filter(|l| l.starts_with("# proven_set_method_call ") && l.contains(" key=m "))
        .map(str::to_owned)
        .collect();
    let run = Command::new(&out).output().expect("run binary");
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    assert!(
        run.status.success(),
        "binary failed ({:?})\nstdout:\n{stdout}\nstderr:\n{}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    (report, stdout)
}

fn check(name: &str, src: &str, switch: Option<&str>, expected: &str) {
    let (report, stdout) = compile_and_run(name, src);
    assert_eq!(stdout, expected, "{name}: output differs from node");
    match switch {
        // A body compiled twice (a clone) reports its site twice.
        Some(arms) => assert!(
            !report.is_empty() && report.iter().all(|l| l.ends_with(arms)),
            "{name}: expected one switch `{arms}`, got {report:?}"
        ),
        None => assert!(
            report.is_empty(),
            "{name}: expected no switch, got {report:?}"
        ),
    }
}

/// Two unrelated classes in a module wrapper: one compare, two direct calls.
#[test]
fn two_distinct() {
    check(
        "two_distinct",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  return { P, Q };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        Some("classes=2 arms=2 bodies=2 nullable=false"),
        "P01Q12P23Q34 a0,a1,a1,a2,a2,a3,a3,a4\n",
    );
}

/// Two subclasses inheriting one body beside a third class: the two share one
/// arm. (Two inheriting classes alone are one body: the one-target direct call.)
#[test]
fn inherited_one_arm() {
    check(
        "inherited_one_arm",
        r#"var lib = (function () {
  class A { m(a, b) { return 'A' + a + b; } }
  class B extends A { x() {} }
  class C extends A { y() {} }
  class Q { m(a, b) { return 'Q' + a + b; } }
  return { A, B, C, Q };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.B(), new lib.C(), new lib.Q()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        Some("classes=3 arms=2 bodies=2 nullable=false"),
        "A01A12Q23A34A45Q56 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6\n",
    );
}

/// R-ABSENT-ARM: two of the receiver classes lack the method for their
/// instances' life (one has a static of the name). One cold arm throws node's
/// TypeError after the arguments ran; the others are direct calls.
#[test]
fn a_class_without_the_method_throws_after_the_arguments() {
    check(
        "absent",
        r#"class P { m(a, b) { return 'P' + a + b; } }
class Q { m(a, b) { return 'Q' + a + b; } }
class N { z() {} }
class O extends N { static m() { return 'static'; } }
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new P(), new N(), new Q(), new O()];
for (let i = 0; i < objs.length; i++) {
  try { log.push(call(objs[i], i)); } catch (e) { log.push(e instanceof TypeError, e.message); }
}
console.log(log.join(','), O.m());
"#,
        Some("classes=2 arms=2 bodies=2 nullable=false absent=2"),
        "a0,a1,P01,a1,a2,true,x.m is not a function,a2,a3,Q23,a3,a4,true,x.m is not a function static\n",
    );
}

/// Three classes: three arms.
#[test]
fn three() {
    check(
        "three",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  class R { m(a, b) { return 'R' + a + b; } }
  return { P, Q, R };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q(), new lib.R()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        Some("classes=3 arms=3 bodies=3 nullable=false"),
        "P01Q12R23P34Q45R56 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6\n",
    );
}

/// Four classes: the limit, still a switch.
#[test]
fn four() {
    check(
        "four",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  class R { m(a, b) { return 'R' + a + b; } }
  class S { m(a, b) { return 'S' + a + b; } }
  return { P, Q, R, S };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q(), new lib.R(), new lib.S()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        Some("classes=4 arms=4 bodies=4 nullable=false"),
        "P01Q12R23S34P45Q56R67S78 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6,a6,a7,a7,a8\n",
    );
}

/// Five classes: over `PROVEN_SET_CLASSES`, the generic site.
#[test]
fn five() {
    check(
        "five",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  class R { m(a, b) { return 'R' + a + b; } }
  class S { m(a, b) { return 'S' + a + b; } }
  class T { m(a, b) { return 'T' + a + b; } }
  return { P, Q, R, S, T };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q(), new lib.R(), new lib.S(), new lib.T()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        None,
        "P01Q12R23S34T45P56Q67R78S89T910 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6,a6,a7,a7,a8,a8,a9,a9,a10\n",
    );
}

/// A literal receiver beside the classes: the set is open, no switch.
#[test]
fn open_set() {
    check(
        "open_set",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  return { P, Q };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q(), { m(a, b) { return 'L' + a + b; } }];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        None,
        "P01Q12L23P34Q45L56 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6\n",
    );
}

/// A receiver that may be null or undefined: the property read tests it before
/// the switch, and node's TypeError comes before any argument is evaluated.
#[test]
fn nullable() {
    check(
        "nullable",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  return { P, Q };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
const maybe = [new lib.P(), null, new lib.Q(), undefined];
for (let j = 0; j < 4; j++) { try { console.log(call(maybe[j], 10 + j)); } catch (e) { console.log(e instanceof TypeError, e.message, log.length); } }
"#,
        Some("classes=2 arms=2 bodies=2 nullable=false"),
        "P01Q12P23Q34 a0,a1,a1,a2,a2,a3,a3,a4\nP1011\ntrue Cannot read properties of null (reading 'm') 10\nQ1213\ntrue Cannot read properties of undefined (reading 'm') 12\n",
    );
}

/// A class whose `m` is an own field holding a function: not closed.
#[test]
fn field_function() {
    check(
        "field_function",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class F { m = (a, b) => 'F' + a + b; }
  return { P, F };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.F()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        None,
        "P01F12P23F34 a0,a1,a1,a2,a2,a3,a3,a4\n",
    );
}

/// A prototype method replaced anywhere in the program: not closed.
#[test]
fn reassigned() {
    check(
        "reassigned",
        r#"var lib = (function () {
  class P { m(a, b) { return 'P' + a + b; } }
  class Q { m(a, b) { return 'Q' + a + b; } }
  return { P, Q };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.P(), new lib.Q()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
lib.Q.prototype.m = function (a, b) { return 'q' + a + b; };
console.log(call(objs[1], 7));
"#,
        None,
        "P01Q12P23Q34 a0,a1,a1,a2,a2,a3,a3,a4\nq78\n",
    );
}

/// A base method and its override: the declaring classes keep own arms.
#[test]
fn overridden() {
    check(
        "overridden",
        r#"var lib = (function () {
  class A { m(a, b) { return 'A' + a + b; } }
  class B extends A { m(a, b) { return 'B' + a + b; } }
  class C extends A { y() {} }
  return { A, B, C };
})();
const log = [];
function arg(x) { log.push('a' + x); return x; }
function call(x, i) { return x.m(arg(i), arg(i + 1)); }
const objs = [new lib.A(), new lib.B(), new lib.C()];
let s = '';
for (let i = 0; i < objs.length * 2; i++) s += call(objs[i % objs.length], i);
console.log(s, log.join(','));
"#,
        Some("classes=3 arms=3 bodies=2 nullable=false"),
        "A01B12A23A34B45A56 a0,a1,a1,a2,a2,a3,a3,a4,a4,a5,a5,a6\n",
    );
}
