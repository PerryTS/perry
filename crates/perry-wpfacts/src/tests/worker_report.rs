//! R-HOSTREPORT, the Worker's part (`builtins::worker_reports`): what ends a
//! Worker is read once more to be sent to the parent (perry-stdlib
//! worker_threads/worker_error.rs and worker_error/properties.rs). Every
//! getter of the value and of its prototype chain runs, a `cause` is read as
//! the value itself, `code` and what is no Error are cloned, and a Proxy on
//! the chain runs its traps. A program without a Worker keeps the readers of
//! the printed report alone. The last tests hold the other reads the runtime
//! makes by itself: a rejection's reason, the `stack` of an Error subclass
//! instance, an `error` event nobody listens to, a capture callback.
use super::*;

const WORKER: &str = "const w = new Worker(String(process.argv[2]));\n\
w.on(\"error\", () => {});\n";

fn compute(src: &str, sabotage: Option<&str>) -> (ProgramFacts, perry_hir::Module) {
    let src = format!("import {{ Worker }} from \"node:worker_threads\";\n{src}");
    let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    (pf, hir)
}

/// Whether the body of function `probe` is one the program may run.
fn runs(src: &str, sabotage: Option<&str>) -> bool {
    let (pf, hir) = compute(src, sabotage);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "probe")
        .expect("probe")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// `probe` runs exactly because the program has a Worker.
#[track_caller]
fn worker_row(body: &str) {
    let src = format!("function probe(): any {{ return 1; }}\n{body}");
    let with = format!("{WORKER}{src}");
    assert!(runs(&with, None), "the Worker's report runs it");
    assert!(!runs(&src, None), "no Worker: nothing runs it");
    assert!(!runs(&with, Some("workerreport")), "negative control");
}

const ERROR: &str = "const e: any = new TypeError(\"m\");\n";

#[test]
fn a_getter_under_any_key_runs() {
    for key in ["cause", "code", "errors", "extra"] {
        worker_row(&format!(
            "{ERROR}Object.defineProperty(e, \"{key}\", {{ get: probe }});\nthrow e;\n"
        ));
    }
}

#[test]
fn a_getter_of_the_prototype_chain_runs() {
    worker_row(
        "class E extends Error {}\n\
Object.defineProperty(E.prototype, \"extra\", { get: probe });\nthrow new E(\"x\");\n",
    );
}

#[test]
fn a_cause_is_read_as_the_value_itself() {
    worker_row(&format!(
        "{ERROR}const c: any = new RangeError(\"c\");\nconst d: any = new Error(\"d\");\n\
Object.defineProperty(d, \"extra\", {{ get: probe }});\nc.cause = d;\n\
Object.defineProperty(e, \"cause\", {{ get() {{ return c; }} }});\nthrow e;\n"
    ));
}

#[test]
fn a_code_and_a_value_that_is_no_error_are_cloned() {
    worker_row(&format!(
        "{ERROR}const k: any = {{ n: 1 }};\nObject.defineProperty(k, \"x\", {{ enumerable: true, get: probe }});\n\
e.code = k;\nthrow e;\n"
    ));
    worker_row(
        "const k: any = { n: 1 };\nObject.defineProperty(k, \"x\", { enumerable: true, get: probe });\n\
throw { k };\n",
    );
}

#[test]
fn a_proxy_on_the_chain_runs_its_traps() {
    for trap in ["getPrototypeOf", "ownKeys", "getOwnPropertyDescriptor"] {
        worker_row(&format!(
            "{ERROR}Object.setPrototypeOf(e, new Proxy(TypeError.prototype, {{ {trap}: probe }} as any));\nthrow e;\n"
        ));
    }
}

#[test]
fn a_getter_a_descriptor_trap_returns_runs() {
    worker_row(&format!(
        "{ERROR}Object.setPrototypeOf(e, new Proxy({{}}, {{ getOwnPropertyDescriptor() {{ \
return {{ get: probe, configurable: true }}; }} }} as any));\nthrow e;\n"
    ));
}

/// What a getter of the report throws ends the Worker in its place.
#[test]
fn what_a_getter_throws_is_reported_itself() {
    worker_row(&format!(
        "{ERROR}const t: any = new Error(\"t\");\nObject.defineProperty(t, \"extra\", {{ get: probe }});\n\
Object.defineProperty(e, \"cause\", {{ get() {{ throw t; }} }});\nthrow e;\n"
    ));
}

/// The printed report's own row: the `stack` of an Error subclass instance is
/// built from `name`, which no `toString` of the class hides.
#[test]
fn the_printed_report_reads_name() {
    let src = "function probe(): any { return \"E\"; }\n\
class E extends Error { toString() { return \"s\"; } }\n\
Object.defineProperty(E.prototype, \"name\", { get: probe });\nthrow new E(\"x\");\n";
    assert!(runs(src, None));
}

/// A capture callback is handed the reported value.
#[test]
fn a_capture_callback_gets_the_reported_value() {
    for set in ["set", "add"] {
        let src = format!(
            "function probe(): any {{ return 1; }}\n\
process.{set}UncaughtExceptionCaptureCallback((e: any) => {{ console.log(e.extra); return true; }});\n\
{ERROR}Object.defineProperty(e, \"extra\", {{ get: probe }});\nthrow e;\n"
        );
        assert!(runs(&src, None), "{set}");
    }
}

/// Without an accessor the report costs no proof.
#[test]
fn a_reported_error_without_an_accessor_keeps_every_proof() {
    let src = format!(
        "{WORKER}class B {{ n = 1; m(): number {{ return this.n; }} }}\n\
class E extends Error {{ b = new B(); }}\n\
const e = new E(\"x\");\nconsole.log(e.b.m(), e.b.n);\n\
setTimeout(() => {{ console.log(e.b.m()); if (process.argv[3]) throw e; }}, 0);\n"
    );
    let verdicts = |sabotage| {
        let (pf, _) = compute(&src, sabotage);
        pf.sites
            .iter()
            .map(|s| (s.byte_offset, s.key.clone(), s.verdict.clone()))
            .collect::<Vec<_>>()
    };
    let with = verdicts(None);
    assert!(
        with.iter()
            .any(|(_, k, v)| k == "m" && *v == Verdict::T0Mono),
        "{with:?}"
    );
    assert_eq!(with, verdicts(Some("workerreport")));
}

/// The reason of a rejection is asked for its own `stack` first.
#[test]
fn a_rejected_proxy_runs_its_descriptor_trap() {
    let src = "function probe(): any { return undefined; }\n\
process.on(\"uncaughtException\", () => {});\n\
Promise.reject(new Proxy({ a: 1 }, { getOwnPropertyDescriptor: probe }));\n";
    assert!(runs(src, None));
}

/// The `stack` accessor of a subclass instance reads `name` and `message`,
/// whoever reads `stack`.
#[test]
fn the_stack_of_a_subclass_instance_reads_name_and_message() {
    for key in ["name", "message"] {
        let src = format!(
            "function probe(): any {{ return \"E\"; }}\nclass E extends Error {{}}\n\
Object.defineProperty(E.prototype, \"{key}\", {{ get: probe }});\n\
console.log(typeof new E().stack);\n"
        );
        assert!(runs(&src, None), "{key}");
    }
}

/// `emit("error", value)` without a listener names the inspected value.
#[test]
fn an_unheard_error_event_inspects_its_value() {
    let src = |event: &str| {
        format!(
            "import {{ EventEmitter }} from \"node:events\";\n\
function probe(): any {{ return \"c\"; }}\n\
const v: any = {{ [Symbol.for(\"nodejs.util.inspect.custom\")]: probe }};\n\
try {{ new EventEmitter().emit(\"{event}\", v); }} catch {{}}\n"
        )
    };
    assert!(runs(&src("error"), None));
    assert!(!runs(&src("data"), None), "another event inspects nothing");
}

/// The kind of a `cause` is asked for with Object.prototype.toString.
#[test]
fn a_to_string_tag_getter_of_a_cause_runs() {
    worker_row(&format!(
        "{ERROR}const c: any = new Error(\"c\");\n\
Object.defineProperty(c, Symbol.toStringTag, {{ get: probe }});\ne.cause = c;\nthrow e;\n"
    ));
}

/// The value of a descriptor a trap returns is read as a property's own.
#[test]
fn a_cause_a_descriptor_trap_returns_is_read() {
    worker_row(&format!(
        "{ERROR}const c: any = new Error(\"c\");\n\
Object.defineProperty(c, \"extra\", {{ get: probe }});\n\
Object.setPrototypeOf(e, new Proxy(TypeError.prototype, {{\n\
ownKeys: () => [\"cause\"],\n\
getOwnPropertyDescriptor: () => ({{ value: c, configurable: true }}) }}));\nthrow e;\n"
    ));
}

/// A Worker whose code is a String is one like any other.
#[test]
fn an_eval_worker_reports_the_same_way() {
    let src = format!(
        "function probe(): any {{ return 1; }}\n\
const w = new Worker(\"1\", {{ eval: true }});\nw.on(\"error\", () => {{}});\n\
{ERROR}Object.defineProperty(e, \"extra\", {{ get: probe }});\nthrow e;\n"
    );
    assert!(runs(&src, None));
    assert!(!runs(&src, Some("workerreport")), "negative control");
}
