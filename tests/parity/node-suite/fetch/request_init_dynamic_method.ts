// Regression test for #5458: `new Request(url, init)` must read `method` (and `body`/`headers`)
// from a *runtime* init object, not only from inline object literals. Codegen's
// `extract_options_fields` fast path recognized inline `{...}` literals, recorded option-object ...
// Inline literal (fast path) — always worked.
console.log("A=" + new Request("http://h/x", { method: "POST" }).method);
// Function-call result as init (was dropped → GET).
function f(): RequestInit { return { method: "POST" }; }
console.log("B=" + new Request("http://h/x", f()).method);
// Ternary-returning-literal call result (was dropped → GET).
function g(b: boolean): RequestInit { return b ? { method: "PUT" } : { method: "POST" }; }
console.log("C=" + new Request("http://h/x", g(false)).method);
// Plain const-bound literal (fast path via option_object_locals).
const d: RequestInit = { method: "POST" };
console.log("D=" + new Request("http://h/x", d).method);
// Spread literal (was dropped → GET).
const e = { method: "POST" };
console.log("E=" + new Request("http://h/x", { ...e }).method);
// Runtime init also carries body/headers through the fallback.
function h(): RequestInit { return { method: "PUT", body: "a=1", headers: { "x-test": "1" } }; }
const r = new Request("http://h/x", h());
console.log("F=" + r.method);
