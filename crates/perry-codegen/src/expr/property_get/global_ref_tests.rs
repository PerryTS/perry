//! Under a native host the host realm owns every global and replaces `console`
//! and the timers with its own values: a global read is a read of the realm's
//! global object, never a call to a Perry console or timer intrinsic. The
//! default target keeps its intrinsics.
use crate::expr::class_field_barrier_tests::ir_opts;

fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "main", "main.ts").unwrap();
    let mut opts = ir_opts();
    opts.program_layouts = std::sync::Arc::new(crate::layout_families::compute(
        [("main.ts", &m)],
        true,
        &Default::default(),
    ));
    let births = crate::module_birth_shapes(&m, opts.clone()).unwrap();
    let ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape));
    opts.static_shape_ids = ids.into_iter().collect();
    let ir = String::from_utf8(crate::compile_module(&m, opts).unwrap())
        .expect("LLVM IR should be UTF-8");
    go_body(&ir).to_string()
}

/// The body of `go`, the function each program exports (the module entry's
/// own event-loop and exit calls are not the program's global reads).
fn go_body(ir: &str) -> &str {
    let at = ir
        .find("@perry_fn_main__go(")
        .and_then(|p| {
            ir[..p]
                .rfind("define ")
                .filter(|d| !ir[*d..p].contains('\n'))
        })
        .unwrap_or_else(|| panic!("no body for go: {ir}"));
    let end = ir[at..].find("\n}\n").unwrap() + at;
    &ir[at..end]
}

/// The Perry console / timer intrinsics a call instruction reaches.
#[cfg(feature = "native-frontend-host")]
fn intrinsic_calls(ir: &str) -> Vec<&str> {
    ir.lines()
        .filter(|line| line.contains("call ") && !line.trim_start().starts_with("declare"))
        .filter(|line| {
            [
                "@js_console_",
                "@js_set_timeout",
                "@js_set_interval",
                "@js_clear_timeout",
                "@js_clear_interval",
                "@js_timer_",
                "@js_install_global_value_surfaces",
            ]
            .iter()
            .any(|symbol| line.contains(symbol))
        })
        .collect()
}

/// A read of the realm's global object (either two-phase entry).
fn reads_global_object(ir: &str) -> bool {
    ir.lines().any(|line| {
        line.contains("call ")
            && (line.contains("@js_get_global_this(") || line.contains("@js_get_global_core("))
    })
}

const PROGRAMS: [(&str, &str); 4] = [
    (
        "console.log",
        "export function go(x: any) { console.log(x); }",
    ),
    (
        "setTimeout",
        "export function go(f: any) { setTimeout(f, 0); }",
    ),
    (
        "typeof setTimeout",
        "export function go() { return typeof setTimeout; }",
    ),
    (
        "globalThis.console",
        "export function go() { return globalThis.console; }",
    ),
];

#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_console_and_timers_are_global_reads() {
    for (label, source) in PROGRAMS {
        let text = ir(source);
        assert!(reads_global_object(&text), "{label}: no global read");
        let calls = intrinsic_calls(&text);
        assert!(calls.is_empty(), "{label}: {calls:?}");
    }
}

/// A world the host has not given its own `console` (an Electron preload's
/// worker image) reads the runtime's console namespace from the global: the
/// dispatch bucket its member call needs is installed at the read, and the
/// call is still the global's member, not a console intrinsic.
#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_console_read_installs_the_runtime_console_bucket() {
    let installs = |text: &str| {
        text.lines()
            .any(|l| l.contains("call ") && l.contains("@js_nm_install_console"))
    };
    for (label, source) in [PROGRAMS[0]] {
        assert!(installs(&ir(source)), "{label}: no console bucket install");
    }
    for (label, source) in [PROGRAMS[1], PROGRAMS[2]] {
        assert!(
            !installs(&ir(source)),
            "{label}: timers install the console bucket"
        );
    }
}

/// A realm data global read (`console`, `Symbol`, `Array`) under a native host
/// is the entered realm's global object read, never the load from the agent's
/// own realm global (`layout_read::begin_global`): that object is Perry's
/// realm, not the host's, so the load would hand the program the runtime's
/// console / intrinsic where the host global has its own.
const DATA_GLOBAL_PROGRAMS: [(&str, &str); 3] = [
    (
        "console",
        "export function go(x: any) { console.log(x); return console; }",
    ),
    ("Symbol", "export function go() { return Symbol; }"),
    ("Array", "export function go() { return Array; }"),
];

fn agent_realm_loads(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.trim_start().starts_with("l2g."))
        .count()
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_data_global_reads_are_the_host_globals() {
    for (label, source) in DATA_GLOBAL_PROGRAMS {
        let text = ir(source);
        assert_eq!(
            agent_realm_loads(&text),
            0,
            "{label}: reads the agent realm global"
        );
        assert!(reads_global_object(&text), "{label}: no global read");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn default_target_data_global_reads_load_the_realm_slot() {
    for (label, source) in DATA_GLOBAL_PROGRAMS {
        assert!(
            agent_realm_loads(&ir(source)) > 0,
            "{label}: no realm slot load"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn default_target_keeps_console_and_timer_intrinsics() {
    // `console` is Perry's console namespace: its surface is installed and
    // the member is read from the namespace, never from the global object.
    let console = ir(PROGRAMS[0].1);
    assert!(
        console
            .lines()
            .any(|l| l.contains("call ") && l.contains("@js_nm_install_console")),
        "console.log lost its intrinsic: {console}"
    );
    assert!(
        !reads_global_object(&console),
        "console.log reads the global: {console}"
    );
    let timer = ir(PROGRAMS[1].1);
    assert!(
        timer
            .lines()
            .any(|l| l.contains("call ")
                && (l.contains("@js_set_timeout") || l.contains("@js_timer_"))),
        "setTimeout lost its intrinsic: {timer}"
    );
}

/// Feather replaces many more globals than `console` and the timers (fetch,
/// URL, Blob, structuredClone, FinalizationRegistry, ...): none of them binds a
/// Perry intrinsic by name either.
#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_replaced_web_globals_are_global_reads() {
    let text = ir("export function go(x: any, f: any) {
        const u = new URL(x);
        const c = structuredClone(x);
        const r = fetch(x);
        const g = new FinalizationRegistry(f);
        const b = new Blob([x]);
        return [u, c, r, g, b, globalThis.fetch, globalThis.URL];
    }");
    assert!(reads_global_object(&text));
    let by_name: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("call ") && !line.trim_start().starts_with("declare"))
        .filter(|line| {
            [
                "structured_clone",
                "@js_fetch",
                "@js_url_",
                "finalization",
                "@js_blob_",
            ]
            .iter()
            .any(|symbol| line.contains(symbol))
        })
        .collect();
    assert!(by_name.is_empty(), "{by_name:?}");
}

fn binding_probes(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.contains("call ") && l.contains("@js_global_binding_probe("))
        .count()
}

/// A static global read under a native host probes the entered realm's binding
/// object (the inner Window, an ordinary object) first, one probe per read; its
/// miss is the read of the global object as before, so that read stays.
#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_global_reads_probe_the_binding_object_first() {
    for (label, source, reads) in [
        (
            "Math",
            "export function go(x: any) { return Math.round(Math.min(x, 1)); }",
            2,
        ),
        (
            "Array",
            "export function go(x: any) { return Array.isArray(x); }",
            1,
        ),
        (
            "console",
            "export function go(x: any) { console.log(x); }",
            1,
        ),
        (
            "typeof",
            "export function go() { return typeof setTimeout; }",
            1,
        ),
    ] {
        let text = ir(source);
        assert_eq!(binding_probes(&text), reads, "{label}: {text}");
        assert!(
            reads_global_object(&text),
            "{label}: no global object read on the miss"
        );
        assert_eq!(
            agent_realm_loads(&text),
            0,
            "{label}: reads the agent realm global"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn default_target_never_probes_the_binding_object() {
    for (label, source) in DATA_GLOBAL_PROGRAMS {
        assert_eq!(binding_probes(&ir(source)), 0, "{label}");
    }
}

/// Accessor globals read by name (LAZY3E): the required read and `typeof`.
const ACCESSOR_GLOBAL_PROGRAMS: [(&str, &str); 5] = [
    (
        "performance",
        "export function go() { return performance; }",
    ),
    ("navigator", "export function go() { return navigator; }"),
    (
        "typeof crypto",
        "export function go() { return typeof crypto; }",
    ),
    (
        "localStorage",
        "export function go() { return localStorage; }",
    ),
    (
        "sessionStorage",
        "export function go() { return sessionStorage; }",
    ),
];

fn accessor_global_calls(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.contains("call ") && l.contains("@js_global_accessor_get("))
        .count()
}

/// The read calls the slot's getter on the realm's core, with the ordinary
/// read (the full entry) only behind its decline.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn default_target_accessor_global_reads_call_the_getter_first() {
    for (label, source) in ACCESSOR_GLOBAL_PROGRAMS {
        let text = ir(source);
        assert_eq!(accessor_global_calls(&text), 1, "{label}: no accessor call");
        assert!(
            text.lines()
                .any(|l| l.trim_start().starts_with("gacc.miss")),
            "{label}: no decline block"
        );
    }
    // The global object itself is no accessor read.
    let text = ir("export function go() { return globalThis; }");
    assert_eq!(accessor_global_calls(&text), 0);
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_accessor_global_reads_are_the_host_globals() {
    for (label, source) in ACCESSOR_GLOBAL_PROGRAMS {
        let text = ir(source);
        assert_eq!(
            accessor_global_calls(&text),
            0,
            "{label}: calls the agent realm"
        );
        assert!(reads_global_object(&text), "{label}: no global read");
    }
}
