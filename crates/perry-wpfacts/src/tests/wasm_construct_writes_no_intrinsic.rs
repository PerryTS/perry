//! A WebAssembly JS API construct (`new WebAssembly.Module`,
//! `WebAssembly.instantiate`, ...) reads its operands and calls the
//! imported functions; it writes no object (WebAssembly JS API, "read the
//! imports"). Its operands escape, but a builtin prototype on an operand's
//! chain (`Object.prototype` under the import object) is not written: before
//! `Gen::wasm_construct` the operands were sent to unmodeled code, which made
//! `Object.prototype` and `Function.prototype` "may be written" (undici's
//! llhttp loader, client-h1.js).
use super::*;

fn holds(pf: &ProgramFacts) -> Vec<String> {
    [
        &pf.fnproto_bind_written,
        &pf.fnproto_borrow_written,
        &pf.array_iteration_written,
        &pf.typed_metadata_written,
        &pf.array_methods_written,
        &pf.array_iterator_close_written,
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect()
}

#[test]
fn wasm_module_and_instantiate_write_no_builtin_prototype() {
    let pf = facts(
        r#"
        const bytes: any = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]);
        const mod: any = new WebAssembly.Module(bytes);
        console.log(typeof mod);
        const imports: any = { env: { on_body: (p: number, n: number) => p + n } };
        WebAssembly.instantiate(bytes, imports).then((r: any) => console.log(typeof r));
        const o: any = { a: 1 };
        console.log(o.hasOwnProperty("a"), [1, 2].map((x: number) => x + 1));
    "#,
    );
    let h = holds(&pf);
    assert!(h.is_empty(), "{h:?}");
}
