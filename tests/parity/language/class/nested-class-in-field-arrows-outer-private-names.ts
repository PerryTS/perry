// A class nested in an arrow held by a field reads the private names of its own outer evaluation only.
function make(k: string) {
  class Outer {
    #x = k;
    #m() { return "m" + this.#x; }
    build = () => {
      class Inner {
        has(o: any) { return #x in o; }
        read(o: any) { return o.#x; }
        write(o: any) { o.#x = "changed"; return "written"; }
        call(o: any) { return o.#m(); }
      }
      return new Inner();
    };
    #hidden = (own: string) => { class Inner { #v = own; has(o: any) { return #x in o; } read(o: any) { return o.#x + this.#v; } call(o: any) { return [1].map(() => o.#m()).join(); } } return new Inner(); };
    twice = () => () => { const Inner = class { has(o: any) { return #x in o; } read(o: any) { return o.#x; } call(o: any) { return o.#m(); } }; return new Inner(); };
    later = async () => { await 0; class Inner { has(o: any) { return #x in o; } read(o: any) { return o.#x; } call(o: any) { return o.#m(); } } return new Inner(); };
    object = { build: () => { class Inner { has(o: any) { return #x in o; } read(o: any) { return o.#x; } call(o: any) { return o.#m(); } } return new Inner(); } };
    direct = () => [1].map(() => this.#x + this.#m()).join();
    all(): any[] { return [this.build(), this.#hidden("v" + k), this.twice()(), this.object.build()]; }
    through(other: any): any[] { return [other.build(), other.twice()(), other.object.build()]; }
    value() { return this.#x; }
  }
  return Outer as any;
}
const os: any[] = ["a", "b", "c"].map((k) => { const O = make(k); return new O(); });
const show = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
const table = (inners: any[]) => inners.map((inner) => os.map((o) => ["has", "read", "call"].map((k) => show(() => inner[k](o))).join()).join(" ")).join(" | ");
for (const o of os) console.log(o.direct(), table(o.all()));
for (const by of os) for (const o of os) console.log(table(by.through(o)));
(async () => {
  for (const o of os) console.log(table([await o.later()]));
  for (const i of [0, 1, 2]) for (const j of [0, 1, 2]) if (i !== j) console.log(i, j, show(() => os[i].build().write(os[j])), os[j].value());
  console.log(show(() => os[1].build().write(os[1])), os[1].value());
})();
