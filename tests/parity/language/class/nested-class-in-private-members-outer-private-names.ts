// Private, static and async members that hold such a nested class, and private members inside it.
const T = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
function getter(k: string) { return class Outer { #x = k; get #n() { class In { #v = "v" + k; go(p: any) { return p.#x + this.#v; } } return new In(); } node() { return this.#n; } }; }
function setter(k: string) { return class Outer { #x = k; out: any; set #n(q: any) { class In { #v = q + k; go(p: any) { return p.#x + this.#v; } } this.out = new In(); } node() { this.#n = "v"; return this.out; } }; }
function stat(k: string) { return class Outer { #x = k; static #n(o: any) { class In { #v = "v" + k; go(p: any) { return p.#x + this.#v; } } return new In(); } node() { return Outer.#n(this); } }; }
function inner(k: string) { return class Outer { #x = k; node() { class In { #v = "v" + k; #h(p: any) { return p.#x + this.#v; } get #g() { return this.#v; } #deflt(p: any, a = p.#x) { return a + this.#g; } go(p: any) { return this.#h(p) + this.#deflt(p); } } return new In(); } }; }
function asy(k: string) { return class Outer { #x = k; async #n() { await 0; class In { #v = "v" + k; go(p: any) { return p.#x + this.#v; } } return new In(); } node() { return this.#n(); } }; }
(async () => { for (const make of [getter, setter, stat, inner, asy]) {
  const os: any[] = ["a", "b", "c"].map((k) => { const O: any = make(k); return new O(); }), n: any[] = [], n2: any[] = [];
  for (const o of os) { n.push(await o.node()); n2.push(await o.node()); }
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) console.log(make.name, i, j, [T(() => n[i].go.call(n[j], os[i])), T(() => n[i].go.call(n[j], os[j])), T(() => n[i].go(os[j])), T(() => n[i].go.call(n2[i], os[i])), T(() => { const g = n[i].go; return g.call(n2[j], os[i]); })].join());
} })();
