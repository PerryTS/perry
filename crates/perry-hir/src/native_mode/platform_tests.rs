//! `declare const __platform__: number`: the system a program is compiled for.

use super::ir::{Machine, Stmt, Value};
use super::lower_tests::{lower, lower_files_for};

const PLATFORM: &str = "declare const __platform__: number\n";

/// The bodies of the functions of a file for the system with this number.
fn bodies(platform: u32, body: &str) -> Vec<Vec<Stmt>> {
    let source = format!("{PLATFORM}{body}");
    let module = lower_files_for(platform, &[("a.ts", &source)])
        .unwrap_or_else(|(_, error)| panic!("{body}\n{error}"));
    module.functions.into_iter().map(|f| f.body).collect()
}

fn gives(value: i128) -> Vec<Stmt> {
    vec![Stmt::Return(Some(Value::Int(Machine::I32, value)))]
}

#[test]
fn it_is_the_number_of_the_system() {
    for platform in [0, 2, 4] {
        let body = "export function f(): u32 { return __platform__ }";
        assert_eq!(bodies(platform, body), [gives(platform as i128)]);
    }
}

#[test]
fn a_constant_of_the_file_with_that_name_keeps_its_value() {
    let module = lower("const __platform__ = 5\nexport function f(): u32 { return __platform__ }");
    assert_eq!(module.functions[0].body, gives(5));
}

#[test]
fn a_ruled_out_branch_is_not_part_of_the_program() {
    let c = "declare function mac(): i32\ndeclare function linux(): i32\n";
    for body in [
        "export function f(): i32 { if (__platform__ === 0) return mac(); return linux() }",
        "export function f(): i32 { if (__platform__ !== 0) { return linux() } else { return mac() } }",
        "export function f(): i32 { return __platform__ === 0 ? mac() : linux() }",
        "export function f(): i32 { return !(__platform__ === 0) ? linux() : mac() }",
        "const APPLE = __platform__ === 0 || __platform__ === 1
         export function f(): i32 { if (APPLE) return mac(); else return linux() }",
    ] {
        let source = format!("{c}{body}");
        for (platform, function) in [(0, 0), (4, 1)] {
            let text = format!("{:?}", bodies(platform, &source));
            assert!(
                text.contains(&format!("External({function})")),
                "{body}\n{text}"
            );
            assert_eq!(text.matches("External(").count(), 1, "{body}\n{text}");
            assert!(!text.contains("If("), "{body}\n{text}");
        }
    }
}

#[test]
fn a_known_side_of_and_and_or_leaves_the_other() {
    let body = "declare function mac(): i32
        export function f(a: u32): u32 { if (__platform__ === 0 && mac() === 1) return 7; return a }
        export function g(a: u32): u32 { if (__platform__ === 4 || mac() === 1) return 7; return a }
        export function h(a: u32): u32 { if (__platform__ === 4 && a === 1) return 7; return a }";
    let all = bodies(4, body);
    assert!(!format!("{all:?}").contains("External("), "{all:?}");
    assert_eq!(all[1], gives(7));
    let last = format!("{:?}", all[2]);
    assert!(last.contains("Return(Some(Int(I32, 7)))"), "{last}");
    assert!(last.starts_with("[If(Compare(Eq,"), "{last}");
}

#[test]
fn top_level_constants_and_other_files_use_it() {
    let flags = "declare const __platform__: number
        const APPLE = __platform__ === 0
        export const CREATE: i32 = APPLE ? 0x200 : 0x40
        export const EITHER: i32 = CREATE | (__platform__ === 4 ? 0x80000 : 0x1000000)";
    let user = "import { CREATE, EITHER } from \"./flags.ts\"
        export function f(): i32 { return CREATE }
        export function g(): i32 { return EITHER }";
    for (platform, create, either) in [(0, 0x200, 0x1000200), (4, 0x40, 0x80040)] {
        let module = lower_files_for(platform, &[("flags.ts", flags), ("a.ts", user)])
            .unwrap_or_else(|(_, error)| panic!("{error}"));
        let all: Vec<_> = module.functions.into_iter().map(|f| f.body).collect();
        assert_eq!(all, [gives(create), gives(either)]);
    }
}

#[test]
fn a_local_can_get_its_value_in_either_branch() {
    let body = "export function f(): u32 {
          let x: u32
          if (__platform__ === 0) x = 1
          else x = 2
          return x
        }
        export function g(): u32 {
          let x = 5
          if (__platform__ === 0) x = 1
          return x
        }";
    let text = format!("{:?}", bodies(4, body));
    assert!(!text.contains("If("), "{text}");
    assert!(!text.contains("Int(I32, 1)"), "{text}");
}

#[test]
fn a_test_that_is_not_known_stays() {
    let text = format!(
        "{:?}",
        lower("export function f(a: u32): u32 { if (a === 1) return 2; return 3 }").functions
    );
    assert!(text.contains("If(Compare(Eq,"), "{text}");
}

#[test]
fn no_other_outside_variable_can_be_declared() {
    for body in [
        "declare const other: number\nexport function f(): u32 { return 1 }",
        "declare let __platform__: number\nexport function f(): u32 { return 1 }",
        "declare const __platform__: string\nexport function f(): u32 { return 1 }",
        "declare const __platform__: number, other: number\nexport function f(): u32 { return 1 }",
        "declare let other: number, __platform__: number\nexport function f(): u32 { return 1 }",
    ] {
        let source =
            format!("\"use native\"\nimport {{ type u32 }} from \"@perryts/native\"\n{body}");
        let module = perry_parser::parse_typescript(&source, "a.ts").expect("the source parses");
        let error = super::check_module(&module, "a.ts")
            .expect_err(body)
            .to_string();
        assert!(
            error.contains("cannot `declare` outside variables"),
            "{body}\n{error}"
        );
    }
}
