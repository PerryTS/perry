// A use before the declaration ran.
function run(name: string, f: (n: number) => any) {
  const out: string[] = [];
  for (let n = 1; n <= 3; n++) { try { out.push(JSON.stringify(f(n))); } catch (e) { out.push((e as Error).name + ": " + (e as Error).message); } }
  console.log(name, "|", out.join(" / "));
}
run("array", (n) => { class C { get() { return a[0]; } } const r = new C().get(); const a = [n]; return r; });
run("number", (n) => { class C { get() { return a; } } const r = new C().get(); const a = n; return r; });
run("typeof", (n) => { class C { get() { return typeof a; } } const r = new C().get(); const a = n; return r; });
run("let", (n) => { class C { get() { return a; } } const r = new C().get(); let a = n; return r; });
run("var", (n) => { class C { get() { return a === undefined; } } const r = new C().get(); var a = n; return r; });
run("write", (n) => { class C { set() { a = 5; } } new C().set(); let a = n; return a; });
run("field", (n) => { class C { v = a; } const r = new C().v; const a = n; return r; });
run("static method", (n) => { class C { static get() { return a; } } const r = C.get(); const a = n; return r; });
run("constructor", (n) => { class C { v: any; constructor() { this.v = a; } } const r = new C().v; const a = n; return r; });
run("then later", (n) => { class C { get() { return a; } } const c = new C(); let m = ""; try { c.get(); } catch (e) { m = (e as Error).name; } const a = [n]; return [m, c.get()]; });
run("later class", (n) => { class C { get() { return new D(); } } const r = new C().get(); class D { } return r; });
run("closure", (n) => { const g = () => a; const r = g(); const a = n; return r; });
run("class expression", (n) => { const C = class { get() { return a; } }; const r = new C().get(); const a = n; return r; });
export {};
