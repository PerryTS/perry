//! DEFGLOBAL: `Object.defineProperty(globalObject, "name", { get })` by
//! program code installs a program-owned accessor on the global object
//! (ECMA-262 20.1.2.4 DefinePropertyOrThrow, 10.1.6.3
//! ValidateAndApplyPropertyDescriptor). A later read of that key through
//! the global object, by `globalThis`, an alias or a parameter, is
//! [[Get]] (10.1.8.1 OrdinaryGet step 7: Call(getter, Receiver)): it
//! yields the getter's result, never an unknown value.
use super::*;

const PRE: &str = "class H { v: any = 0; }\n\
     class O { k: number = 1; }\n\
     const h = new H();\n";

fn sees_o(pf: &ProgramFacts) -> bool {
    let v = field(tmpl(pf, "H"), "v");
    !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":O"))
}

fn known(pf: &ProgramFacts) -> bool {
    !field(tmpl(pf, "H"), "v").kind.top
}

/// Getter defined on `globalThis`, read through `globalThis`.
#[test]
fn defglobal_getter_read_via_globalthis() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         Object.defineProperty(globalThis, \"wid\", {{ get: () => o }});\n\
         h.v = (globalThis as any).wid;\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// Getter defined through an alias of the global, read through it.
#[test]
fn defglobal_getter_read_via_alias() {
    let pf = facts(&format!(
        "{PRE}const w: any = globalThis;\n\
         const o = new O();\n\
         Object.defineProperty(w, \"wid\", {{ get: () => o }});\n\
         h.v = w.wid;\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// The stop's shape: a `typeof` guard, the define and the read in
/// functions whose parameter is the global object.
#[test]
fn defglobal_getter_guard_param_shape() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         function ensure(c: any): void {{\n\
           if (typeof c.wid !== \"number\") Object.defineProperty(c, \"wid\", {{ get: () => o }});\n\
         }}\n\
         function getId(t: any): any {{ return t.wid; }}\n\
         const mainWindow: any = globalThis;\n\
         ensure(mainWindow);\n\
         h.v = getId(mainWindow);\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// The same with a number getter: the read is a number (and `undefined`
/// where the define may not have run), nothing unknown.
#[test]
fn defglobal_getter_number_known() {
    let pf = facts(&format!(
        "{PRE}let fallbackWindowId = 1;\n\
         function ensure(c: any): void {{\n\
           if (typeof c.wid !== \"number\") Object.defineProperty(c, \"wid\", {{ get: () => fallbackWindowId }});\n\
         }}\n\
         function getId(t: any): number {{ return t.wid; }}\n\
         ensure(globalThis);\n\
         h.v = getId(globalThis) + 1;\n\
         console.log(h.v);\n"
    ));
    assert!(known(&pf), "{}", pf.dump_text());
}

/// A data descriptor on the global, read through a parameter.
#[test]
fn defglobal_data_read_via_param() {
    let pf = facts(&format!(
        "{PRE}function getId(t: any): any {{ return t.wid; }}\n\
         const w: any = globalThis;\n\
         Object.defineProperty(w, \"wid\", {{ value: new O(), configurable: true }});\n\
         h.v = getId(w);\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// `Object.defineProperties` with a getter on the global.
#[test]
fn defglobal_define_properties_getter() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         Object.defineProperties(globalThis, {{ wid: {{ get: () => o }} }});\n\
         h.v = (globalThis as any).wid;\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// Control: the same getter define on a program object.
#[test]
fn defglobal_control_program_object() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         const box: any = {{}};\n\
         function ensure(c: any): void {{\n\
           if (typeof c.wid !== \"number\") Object.defineProperty(c, \"wid\", {{ get: () => o }});\n\
         }}\n\
         function getId(t: any): any {{ return t.wid; }}\n\
         ensure(box);\n\
         h.v = getId(box);\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// The getter runs with the global object as its receiver (10.1.8.1 step
/// 7, Receiver = the object the read is made on): `this.cfg` in it reads
/// the program global `cfg`.
#[test]
fn defglobal_getter_this_is_global() {
    let pf = facts(&format!(
        "{PRE}(globalThis as any).cfg = new O();\n\
         Object.defineProperty(globalThis, \"wid\", {{ get: function (this: any) {{ return this.cfg; }} }});\n\
         const w: any = globalThis;\n\
         h.v = w.wid;\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// A bare name read of the defined key (the global environment's object
/// record, 9.1.1.4.6 GetBindingValue: [[Get]] of the global object).
#[test]
fn defglobal_getter_bare_name() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         Object.defineProperty(globalThis, \"wid\", {{ get: () => o }});\n\
         h.v = (wid as any);\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}

/// A key the realm declares on the global object (`navigator`, a
/// getter-only accessor there): the program's accessor replaces it
/// (10.1.6.3), and a read through a parameter holding the global object
/// runs the program's getter. Without the getter run here the read would
/// miss the getter's result once the define no longer counts as unmodeled.
#[test]
fn defglobal_getter_declared_key() {
    let pf = facts(&format!(
        "{PRE}const o = new O();\n\
         function getNav(t: any): any {{ return t.navigator; }}\n\
         Object.defineProperty(globalThis, \"navigator\", {{ get: () => o, configurable: true }});\n\
         h.v = getNav(globalThis);\n\
         console.log(h.v);\n"
    ));
    assert!(sees_o(&pf), "{}", pf.dump_text());
}
