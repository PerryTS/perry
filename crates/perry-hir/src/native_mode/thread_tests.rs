//! `thread(run, job)` and `join(thread)`.

use super::check_module;
use super::library::tests::library;
use super::lower_tests::{hir, lower, lower_files};
use super::{entries, lower_program, native_module, SourceFile};

/// A job, and the function a thread runs with it.
const JOB: &str = "import { thread, join, type Thread } from \"@perryts/native\"
    class Job { n: u32 = 0; sum: u32 = 0; worker: Thread | null = null }
    class Other { x: u32 = 0 }
    function work(job: Job): void { job.sum = job.n }\n";

fn with_job(body: &str) -> String {
    format!("{JOB}{body}")
}

fn refuses(body: &str, needle: &str) {
    let body = with_job(body);
    let (_, error) = lower_files(&[("a.ts", &body)]).expect_err(&body);
    let error = error.to_string();
    assert!(error.contains(needle), "{body}\nmessage: {error}");
}

#[test]
fn a_thread_starts_in_a_function_and_join_waits_for_it() {
    let module = lower(&with_job(
        "export function f(job: Job): u32 {
           const t = thread(work, job)
           join(t)
           return job.sum
         }",
    ));
    let work = module
        .functions
        .iter()
        .position(|f| f.symbol == "a.ts:work");
    let work = work.expect("the function of the thread");
    let text = format!("{:?}", module.functions);
    // The function is named by its number, and only there.
    let start = format!("Call(StartThread({work}), Some(Ptr), [Local(0, Ptr)])");
    assert_eq!(text.matches(&start).count(), 1, "{text}");
    assert_eq!(text.matches("StartThread").count(), 1, "{text}");
    assert_eq!(
        text.matches("Do(Call(JoinThread, None, [Local(").count(),
        1,
        "{text}"
    );
    // The program says that it needs the system's threads.
    assert!(format!("{module:?}").contains("has_threads: true"));
    let plain = lower(&with_job("export function f(job: Job): void { work(job) }"));
    assert!(format!("{plain:?}").contains("has_threads: false"));
}

#[test]
fn a_thread_can_start_in_a_function_of_another_native_file() {
    let entry = "import { thread, join } from \"@perryts/native\"
        import { Job, work as run } from \"./b.ts\"
        export function f(job: Job): void { join(thread(run, job)) }";
    let other = "export class Job { n: u32 = 0 }
        export function work(job: Job): void { job.n++ }";
    let module = lower_files(&[("a.ts", entry), ("b.ts", other)]).expect("two files");
    let work = module
        .functions
        .iter()
        .position(|f| f.symbol == "b.ts:work");
    let text = format!("{:?}", module.functions);
    let start = format!("StartThread({})", work.expect("the function"));
    assert!(text.contains(&start), "{text}");
}

#[test]
fn a_thread_is_a_value_as_an_arena_is() {
    use super::ir::{Machine, Scalar};
    let thread = Scalar::from_name("Thread").expect("the type of a thread");
    let module = lower(&with_job(
        "function start(job: Job): Thread { return thread(work, job) }
         function wait(t: Thread | null): void { if (t !== null) join(t) }
         export function f(job: Job): u32 {
           job.worker = start(job)
           let t: Thread | null = null
           t = job.worker
           wait(t)
           job.worker = null
           return job.sum
         }",
    ));
    let function = |name: &str| {
        let found = module.functions.iter().find(|f| f.symbol == name);
        found.expect("a function")
    };
    assert_eq!(function("a.ts:start").result, Some(thread));
    assert_eq!(function("a.ts:wait").params, [thread]);
    let job = module.structs.iter().find(|class| class.name == "Job");
    let worker = &job.expect("the class").fields[2];
    assert_eq!((worker.ty, worker.offset), (thread, 8));
    // As wide as the system's name of a thread, and `null` is one of its values.
    assert_eq!(thread.machine(), Machine::Ptr);
    assert_eq!((thread.size(), thread.align()), (8, 8));
    assert!(thread.is_reference());
}

#[test]
fn a_thread_starts_only_in_a_plain_function_of_one_object() {
    let start = |declared: &str, run: &str| {
        format!("{declared}\nexport function f(job: Job): void {{ thread({run}, job) }}")
    };
    let shape = "takes one object of a native class and returns nothing";
    for declared in [
        "function run(): void {}",
        "function run(a: Job, b: Job): void {}",
        "function run(n: u32): void {}",
        "function run(a: Uint32Array): void {}",
        "function run(job: Job): u32 { return job.n }",
        "function run(job: Job): Job { return job }",
    ] {
        refuses(&start(declared, "run"), shape);
    }
    let name = "`thread` takes the name of a function that a native file declares";
    refuses(
        &start(
            "class Runner { run(job: Job): void {} }",
            "new Runner().run",
        ),
        name,
    );
    refuses(
        &start(
            "class Runner { static run(job: Job): void {} }",
            "Runner.run",
        ),
        name,
    );
    refuses(&start("const run = 1", "run"), name);
    refuses(&start("", "job"), name);
    // A file that is not among the native ones.
    refuses(
        &start("import { regular } from \"./regular.ts\"", "regular"),
        "`regular` is not a function of a native file, so no thread can start in it",
    );
    refuses(
        "export function f(other: Other): void { thread(work, other) }",
        "a `Other` cannot be used as a `Job`",
    );
    refuses(
        "export function f(job: Job): void { thread(work) }",
        "`thread` does not take these arguments",
    );
    refuses(
        "export function f(job: Job): void { thread(work, job, job) }",
        "`thread` does not take these arguments",
    );
}

#[test]
fn a_closure_starts_no_thread() {
    for (run, at) in [
        ("(job: Job) => { job.sum = 1 }", "(job: Job) =>"),
        ("function (job: Job): void { job.sum = 1 }", "function (job"),
    ] {
        let source = format!(
            "\"use native\"\nimport {{ type u32 }} from \"@perryts/native\"\n{}",
            with_job(&format!(
                "export function f(job: Job): void {{ thread({run}, job) }}"
            ))
        );
        let module = perry_parser::parse_typescript(&source, "a.ts").expect("the source parses");
        let error = check_module(&module, "a.ts").expect_err(run);
        let error = error
            .downcast_ref::<crate::error::LowerError>()
            .expect("an error with a source position");
        assert!(
            error
                .message
                .contains("declare the function at the top level"),
            "{}",
            error.message
        );
        let span = error.span.expect("a span");
        let base = module.span.lo.0.min(1);
        assert!(
            source[(span.lo.0 - base) as usize..].starts_with(at),
            "{run}"
        );
    }
}

#[test]
fn what_a_thread_cannot_do_is_refused() {
    let with_thread = |code: &str| {
        format!("export function f(job: Job): void {{ const t = thread(work, job); {code} }}")
    };
    refuses(
        &with_thread("free(t)"),
        "`free` takes memory; a thread is done with once `join` returns",
    );
    refuses(&with_thread("join()"), "`join` takes one thread");
    refuses(&with_thread("join(t, t)"), "`join` takes one thread");
    refuses(
        &with_thread("join(5)"),
        "`join` takes a thread, not a number",
    );
    refuses(
        &with_thread("join(job)"),
        "`join` takes a thread, not a `Job`",
    );
    refuses(
        &with_thread("const n: u32 = t.size"),
        "`Thread` has no property `size`",
    );
    refuses(&with_thread("t.join()"), "`Thread` has no method `join`");
    refuses(
        "export function f(job: Job): void { using t = thread(work, job) }",
        "`using` takes what `alloc` or `arena` returns",
    );
    refuses(
        "export function f(job: Job): u32 { return thread(work, job) }",
        "a `Thread` cannot be used as a number",
    );
}

#[test]
fn a_debug_build_refuses_a_program_with_threads() {
    let body = with_job("export function f(job: Job): void { join(thread(work, job)) }");
    let module = native_module(&hir(&body));
    let source = SourceFile {
        module: &module,
        symbol: Box::new(str::to_string),
        imports: vec![None; module.imports.len()],
        place: Some(Box::new(|at| format!("a.ts:{at}"))),
    };
    let (_, error) = lower_program(&[source], None).expect_err("a program with a thread");
    assert!(
        error
            .to_string()
            .contains("`--native-debug` does not check programs with threads yet"),
        "{error}"
    );
}

#[test]
fn a_regular_file_neither_passes_nor_holds_a_thread() {
    let refused = |body: &str, needle: &str| {
        let module = native_module(&hir(&with_job(body)));
        let source = SourceFile {
            module: &module,
            symbol: Box::new(str::to_string),
            imports: vec![None; module.imports.len()],
            place: None,
        };
        let (_, error) = entries(&[source]).expect_err(body);
        assert!(error.to_string().contains(needle), "{body}\n{error}");
    };
    refused(
        "export function wait(t: Thread): void { join(t) }",
        "a regular file cannot pass this",
    );
    refused(
        "export function start(job: Job): Thread { return thread(work, job) }",
        "a regular file cannot hold this",
    );
    refused(
        "export function start(job: Job): Thread | null { return job.worker }",
        "a regular file cannot hold this",
    );
}

#[test]
fn c_code_sees_a_thread_as_an_address_it_cannot_look_into() {
    let module = library(&[(
        "a.ts",
        &with_job(
            "export function start(job: Job): Thread { return thread(work, job) }
             export function wait(t: Thread | null): void { if (t !== null) join(t) }",
        ),
    )])
    .expect("a library");
    let header = module.header.expect("a header");
    for line in [
        "\nstruct perry_thread;\n",
        "\n    struct perry_thread *worker;\n",
        "\nstruct perry_thread *start(struct Job *job);\n",
        "\nvoid wait(struct perry_thread *t);\n",
    ] {
        assert!(header.contains(line), "{line}\n{header}");
    }
}
