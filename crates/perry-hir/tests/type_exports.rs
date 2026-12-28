//! Exports TypeScript erases bind nothing at run time, so lowering emits no
//! `Export` for them, but a TypeScript importer may name them in an import tsc
//! elides. `Module::type_exports` records them so the compile driver can tell
//! such a name from a missing export (UNUSEDIMP1).

use perry_diagnostics::SourceCache;
use perry_hir::{TypeAugmentation, TypeExport, lower_module};
use perry_parser::parse_typescript_with_cache;

fn type_exports(src: &str) -> Vec<String> {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(src, "type_exports.ts", &mut cache).unwrap();
    let module = lower_module(&parsed.module, "test", "type_exports.ts").unwrap();
    module
        .type_exports
        .iter()
        .map(|entry| match entry {
            TypeExport::Name { exported } => exported.clone(),
            TypeExport::From {
                source,
                imported,
                exported,
            } => format!("{exported}<-{source}:{imported}"),
            TypeExport::Assignment => "=".to_owned(),
        })
        .collect()
}

#[test]
fn erased_export_forms_are_recorded() {
    let src = r#"
interface I { a: number }
type T = string;
const v = 1;
export type { I, T as U };
export { type I as J, v };
export type { Remote as R } from "./remote";
export { type Other, v as w } from "./other";
export type * as Types from "./types";
export declare const ambient: number;
export declare function ambientFn(): void;
export declare namespace AmbientNs { const x: number; }
"#;
    assert_eq!(
        type_exports(src),
        [
            "I",
            "U",
            "J",
            "R<-./remote:Remote",
            "Other<-./other:Other",
            "Types",
            "ambient",
            "ambientFn",
            "AmbientNs",
        ]
    );
}

#[test]
fn default_interface_and_export_assignment_are_recorded() {
    assert_eq!(
        type_exports("export default interface D { a: number }"),
        ["default"]
    );
    assert_eq!(type_exports("const x = 1;\nexport = x;"), ["="]);
}

#[test]
fn value_exports_record_no_type_export() {
    assert!(type_exports(
        "export const a = 1;\nexport function f() {}\nexport class C {}\nexport interface I {}\nexport type T = number;"
    )
    .is_empty());
}

#[test]
fn a_namespace_of_types_is_a_type_export() {
    assert_eq!(
        type_exports("export namespace N { export type T = 1; }"),
        ["N"]
    );
    let namespace = "namespace N { export type T = 1; }";
    assert_eq!(type_exports(&format!("{namespace} export {{ N }};")), ["N"]);
    assert_eq!(
        type_exports(&format!("export {{ N as M }}; {namespace}")),
        ["M"]
    );
    assert_eq!(
        type_exports(&format!("{namespace} export default N;")),
        ["default"]
    );
    let value = "namespace N { export const a = 1; }";
    assert!(type_exports(&format!("{namespace} {value} export {{ N }};")).is_empty());
    assert!(type_exports(&format!("{namespace} {value} export default N;")).is_empty());
}

/// `declare module "./m" { ... }` (module augmentation) adds every name its
/// body declares to `./m`'s exports for tsc; `declare global` adds none.
#[test]
fn module_augmentations_record_their_declared_names() {
    let src = r#"
import { x } from "./m";
declare module "./m" {
    interface Extra { e: number }
    type Alias = string;
    function helper(): void;
    const c: number, d: string;
    namespace Ns { const n: number; }
    enum E { A }
    class K {}
    export interface Exported {}
    export { c as renamed };
}
declare module "pkg" { interface P {} }
declare global { interface G {} }
export const y = x;
"#;
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(src, "augment.ts", &mut cache).unwrap();
    let module = lower_module(&parsed.module, "test", "augment.ts").unwrap();
    let augmentations: Vec<(String, Vec<String>)> = module
        .type_augmentations
        .iter()
        .map(|TypeAugmentation { source, names }| (source.clone(), names.clone()))
        .collect();
    let owned = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(
        augmentations,
        [
            (
                "./m".to_owned(),
                owned(&[
                    "Extra", "Alias", "helper", "c", "d", "Ns", "E", "K", "Exported", "renamed"
                ])
            ),
            ("pkg".to_owned(), owned(&["P"])),
        ]
    );
    assert!(module.type_exports.is_empty());
}
