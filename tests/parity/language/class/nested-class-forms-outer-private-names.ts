// Every way for a method to hold a nested class that reads the private names around it.
const T = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
function decl(k: string) { return class Outer { #x = k; node() { class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; } } return new In(); } }; }
function expr(k: string) { return class Outer { #x = k; node() { const X = class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; }}; return new X(); } }; }
function arrow(k: string) { return class Outer { #x = k; node() { return (() => { const X = class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; }}; return new X(); })(); } }; }
function priv(k: string) { return class Outer { #x = k; #n() { class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; }} return new In(); } node() { return this.#n(); } }; }
function declc(k: string) { class Outer { #x = k; node() { class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; }} return new In(); } } return Outer; }
function sub(k: string, B: any = class {}) { return class Outer extends B { #x = k; node() { class In { #v = "v" + k; go2(p: any) { return p.#x + this.#v; } go3(p: any) { return p.#x; } go4(p: any) { return p.#x + "k" + k; }} return new In(); } } as any; }
for (const make of [decl, expr, arrow, priv, declc, sub]) {
  const os: any[] = ["a", "b", "c"].map((k) => { const O: any = (make as any)(k); return new O(); }), n = os.map((o) => o.node()), n2 = os.map((o) => o.node());
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) console.log(make.name, i, j, ["go2", "go3", "go4"].map((m) => [T(() => n[i][m].call(n[j], os[i])), T(() => n[i][m].call(n[j], os[j])), T(() => n[i][m](os[j])), T(() => n[i][m].call(n2[i], os[j])), T(() => { const g = n[i][m]; return g.call(n2[j], os[i]); })].join()).join(" "));
}
