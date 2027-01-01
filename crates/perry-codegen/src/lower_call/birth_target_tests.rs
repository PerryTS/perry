//! Every target bumps the page heap's class states where Linux does.
//!
//! The shared state never opens (`pheap::ALL_CELLS_PAGED`), so a site that
//! bumps it is correct and always takes the runtime birth: no output test can
//! see the loss. These read the states each function bumps.
#![cfg(not(feature = "native-frontend-host"))]

use crate::compile_module;

const BIRTHS: &str = r#"
class P { x: number; y: number; constructor(x: number, y: number) { this.x = x; this.y = y; } }
export function literal(a: any, b: any) { return { a, b }; }
export function instance(a: number, b: number) { return new P(a, b); }
export function array(a: any, b: any) { return [a, b]; }
export function closure(a: any) { return () => a; }
export function spread(o: any) { return { ...o, z: 1 }; }
"#;
/// The linkage name of `BIRTHS`' functions, up to their own name.
const PREFIX: &str = "perry_fn_births_ts__";
const LINUX: (&str, &str) = ("x86_64-unknown-linux-gnu", "executable");
/// Images with no fixed offset to the runtime's thread-locals.
const OTHERS: [(&str, &str); 9] = [
    ("arm64-apple-macosx15.0.0", "executable"),
    ("arm64-apple-ios17.0", "executable"),
    ("x86_64-apple-macosx15.0.0", "executable"),
    ("x86_64-pc-windows-msvc", "executable"),
    ("aarch64-pc-windows-msvc", "executable"),
    ("aarch64-linux-android", "executable"),
    ("aarch64-unknown-linux-ohos", "executable"),
    ("x86_64-unknown-linux-gnu", "dylib"),
    ("aarch64-unknown-linux-gnu", "dylib"),
];

fn ir(source: &str, (target, output): (&str, &str)) -> String {
    let ast = perry_parser::parse_typescript(source, "births.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "births.ts", "births.ts").unwrap();
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.target = Some(target.into());
    opts.output_type = output.into();
    String::from_utf8(compile_module(&module, opts).unwrap()).unwrap()
}

/// The bodies of `name`: its public entry and its specialized ones.
fn bodies<'a>(ir: &'a str, name: &str) -> Vec<&'a str> {
    let symbol = format!("@{PREFIX}{name}");
    ir.split("\ndefine ")
        .skip(1)
        .filter(|f| {
            f.split_once(&symbol)
                .is_some_and(|(head, rest)| !head.contains('\n') && rest.starts_with(['(', '$']))
        })
        .map(|f| f.split_once("\n}").map_or(f, |(body, _)| body))
        .collect()
}

/// The byte offsets, from the class states' address, of the states `body`
/// bumps. The address is the thread-local itself, or the value the lazy
/// resolver's last block joins.
fn class_states(body: &str) -> Vec<u64> {
    let mut bases = Vec::new();
    let mut label = "";
    for line in body.lines() {
        if let Some(name) = line.strip_suffix(':') {
            label = name;
        }
        let Some((reg, value)) = line.trim().split_once(" = ") else {
            continue;
        };
        if value.contains("threadlocal.address.p0(ptr @PERRY_PHEAP_STATES)")
            || (label.starts_with("arena_state.ready") && value.starts_with("phi ptr "))
        {
            bases.push(reg);
        }
    }
    let mut states: Vec<u64> = body
        .lines()
        .filter_map(|line| {
            let (_, gep) = line.split_once(" = getelementptr i8, ptr ")?;
            let (base, offset) = gep.split_once(", i64 ")?;
            bases.contains(&base).then(|| offset.parse().ok())?
        })
        .collect();
    states.sort_unstable();
    states
}

#[test]
fn every_target_bumps_the_states_linux_bumps() {
    let linux = ir(BIRTHS, LINUX);
    for target in OTHERS {
        let ir = ir(BIRTHS, target);
        for name in ["literal", "instance", "array", "closure"] {
            let states = |ir: &str| -> Vec<Vec<u64>> {
                bodies(ir, name).into_iter().map(class_states).collect()
            };
            let expected = states(&linux);
            assert!(
                expected.iter().any(|s| !s.is_empty()),
                "{name}: Linux bumps no class state"
            );
            assert_eq!(states(&ir), expected, "{target:?} {name}");
        }
        // The copy of a spread bumps the state its row names.
        assert!(
            bodies(&ir, "spread")
                .iter()
                .any(|body| body.contains("call i64 @perry_object_spread_copy(")),
            "{target:?}: a spread is copied by the runtime"
        );
        // Nothing here is larger than a small cell.
        assert!(
            !ir.contains("call ptr @js_inline_arena_state()"),
            "{target:?}: a birth bumps the shared state, which never opens"
        );
        assert!(
            !ir.contains("threadlocal.address.p0(ptr @PERRY_PHEAP_STATES)"),
            "{target:?}: this image has no fixed offset to the states"
        );
    }
}

/// How each image asks for the address: at a body's first birth, and only
/// into a slot of that body, so no activation sees another thread's address.
#[test]
fn the_states_address_is_asked_for_once_per_activation() {
    let source = "export function two(a: any, b: any) { return [{ a }, { b }]; }\n\
         export async function resumed(a: any) { const x = { a }; await a; return [x, { a }]; }";
    for target in OTHERS {
        let ir = ir(source, target);
        let apple_arm = target.0.starts_with("arm64-apple");
        let mut asked = 0;
        for body in ir.split("\ndefine ").skip(1) {
            let body = body.split_once("\n}").map_or(body, |(body, _)| body);
            let lines: Vec<&str> = body.lines().map(str::trim).collect();
            for (at, line) in lines.iter().enumerate() {
                let Some((reg, _)) = line.split_once(" = call ptr @js_pheap_states()") else {
                    continue;
                };
                asked += 1;
                let store = lines[at + 1];
                let slot = store
                    .strip_prefix(&format!("store ptr {reg}, ptr "))
                    .unwrap_or_else(|| panic!("{target:?}: {store}"));
                assert!(
                    lines
                        .iter()
                        .any(|l| l.starts_with(&format!("{slot} = alloca ptr"))),
                    "{target:?}: the address leaves its activation: {store}"
                );
            }
            let hot = format!(", i64 {}", crate::runtime_abi::HOT_TLS_PHEAP_STATES_OFFSET);
            if body.contains("call ptr @js_pheap_states()") {
                assert_eq!(
                    body.contains("arena_state.hot_tls.fast")
                        && lines.iter().any(|l| l.ends_with(&hot)),
                    apple_arm,
                    "{target:?}: Apple aarch64 alone reads the address from HotTls:\n{body}"
                );
            }
        }
        assert!(asked > 0, "{target:?}");
    }
}

/// A cell above the small sizes has no class state: its site keeps the shared
/// one, which sends it to the runtime, and never takes the class states'
/// address for it.
#[test]
fn a_cell_without_a_class_never_bumps_a_class_state() {
    assert_eq!(crate::expr::pheap_class_of(2048), Some(30));
    assert_eq!(crate::expr::pheap_class_of(2056), None);
    assert_eq!(crate::expr::arena_bump_bytes(2056), 2056);
}

/// #8591 off Linux: the public entry asks once and the recursive body takes
/// the class states' address as its hidden parameter.
#[test]
fn a_self_recursive_allocator_hands_on_the_class_states() {
    let source = "class N { l: any; r: any; constructor(l: any, r: any) { this.l = l; this.r = r; } }\n\
         export function tree(d: any): any { if (d <= 0) return null; return new N(tree(d - 1), tree(d - 1)); }";
    let threaded = |ir: &str| ir.contains(&format!("@{PREFIX}tree.__arena("));
    assert!(threaded(&ir(source, LINUX)), "the fixture is not threaded");
    for target in OTHERS {
        let ir = ir(source, target);
        assert!(threaded(&ir), "{target:?}");
        let body = ir
            .split("\ndefine ")
            .find(|f| {
                f.lines()
                    .next()
                    .is_some_and(|l| l.contains(&format!("@{PREFIX}tree.__arena(")))
            })
            .unwrap();
        let body = body.split_once("\n}").unwrap().0;
        assert!(!body.contains("call ptr @js_pheap_states()"), "{body}");
        assert!(
            !body.contains("call ptr @js_inline_arena_state()"),
            "{body}"
        );
        assert!(ir.contains("call ptr @js_pheap_states()"), "{target:?}");
    }
}
