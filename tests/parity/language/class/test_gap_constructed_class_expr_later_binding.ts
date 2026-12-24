// `new (class { ... })()` whose members read a binding declared after it, or
// one written after it.
const run = (name: string, f: () => any) => {
  try { console.log(name, "|", String(f())); } catch (e: any) { console.log(name, "|", e.name, e.message); }
};
run("const", () => { const k = new (class { m = () => s; })(); const s = "b"; return k.m(); });
run("dead zone", () => { const k = new (class { m() { return s; } })(); let r = ""; try { r = k.m(); } catch (e: any) { r = e.name; } const s = "b"; return r + k.m(); });
run("made in a function", () => { function make() { return new (class { m = () => s; })(); } const k = make(); const s = "b"; return k.m(); });
run("made in an arrow", () => { const make = () => new (class { m() { return s; } })(); const k = make(); const s = "b"; return k.m(); });
run("constructed too early", () => { new (class { v = s; })(); const s = "b"; return s; });
run("let", () => { const k = new (class { up() { n++; } get() { return n; } })(); let n = 1; k.up(); n += 5; k.up(); return [n, k.get()]; });
run("written later", () => { let n = 1; const k = new (class { get() { return n; } })(); n = 2; return k.get(); });
run("written by a member", () => { let n = 1; new (class { set() { n = 3; } })().set(); return n; });
run("var", () => { const k = new (class { set() { v = 3; } get() { return v; } })(); var v: any = 1; const r = k.get(); k.set(); return [r, v]; });
run("parameter", () => { const f = (p: any) => { const k = new (class { get() { return p; } })(); p = p + "!"; return k.get(); }; return f("a"); });
run("arguments", () => { const mk = (a: any) => new (class { f: any; constructor(x: any) { this.f = () => x + s; } })(a); const k = mk("a"); const s = "b"; return k.f(); });
run("argument is the binding", () => { let n = 1; const k = new (class { v: any; constructor(x: any) { this.v = x; } get() { return n; } })(n); n = 2; return [k.v, k.get()]; });
run("extends", () => { class B { v() { return 1; } } const mk = () => new (class extends B { m = () => s + this.v(); })(); const k = mk(); const s = "b"; return k.m(); });
run("loop", () => { const fs: any[] = []; for (let i = 0; i < 3; i++) { const k = new (class { m = () => s; })(); const s = i; fs.push(k.m); } return fs.map((f) => f()); });
run("switch", () => { switch (1 as number) { case 1: const k = new (class { m = () => s; })(); const s = "b"; return k.m(); } });
run("in a member", () => { class O { go() { const k = new (class { m = () => s; })(); const s = "b"; return k.m(); } } return new O().go(); });
run("nested", () => { const k = new (class { in() { return new (class { m = () => s; })(); } })(); const s = "b"; return k.in().m(); });
run("constant", () => { const k = new (class { m = () => { (s as any) = 2; }; })(); const s = 1; k.m(); return s; });
run("object literal", () => { const k = { o: new (class { m = () => s; })() }; const s = { v: 1 }; s.v++; return k.o.m() === s && k.o.m().v; });
