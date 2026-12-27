// Classes nested in the methods of a class read the private names of the evaluations around them only.
const show = (name: string, f: () => any) => { try { console.log(name, f()); } catch (e: any) { console.log(name, e.constructor.name); } };
function make(k: string) {
  return class Outer {
    #x = k; #n = 0;
    #m() { return "m" + this.#x; }
    get #g() { return "g" + this.#x; } set #g(v: any) { this.#x = v; }
    get x() { return this.#x; }
    nest() {
      class Middle {
        #y = k + "y"; mid = "mid";
        has(o: any) { return #x in o; }
        read(o: any) { return o.#x + this.#y; }
        deep() {
          class Inner {
            #z = k + "z";
            has(o: any) { return #x in o; }
            read(o: any) { return o.#x; }
            write(o: any, v: any) { o.#x = v; o.#n++; o.#n += 2; return o.#n; }
            call(o: any) { return o.#m() + this.#z; }
            get(o: any) { return o.#g; }
            set(o: any, v: any) { o.#g = v; return o.#g; }
            middle(m: any) { return m.#y; }
            both(o: any, m: any) { return o.#x + m.#y + this.#z; }
            later() { return (o: any, m: any) => [o].map((v) => v.#x + m.#y + this.#z)[0]; }
            field = (o: any) => o.#x + this.#z;
            get reader() { return (o: any) => o.#m(); }
            static peek(o: any) { return o.#x; }
            throwing(o: any) { try { return ({} as any).#x; } catch (e: any) { return e.constructor.name + o.#x; } finally { o.#n = 0; } }
            deeper() { class Deep { all(o: any, m: any, i: any) { return o.#x + m.#y + i.#z; } } return new Deep(); }
          } return new Inner();
        }
      } return new Middle();
    }
  };
}
const A = make("a"), B = make("b");
const a = new A(), b = new B(), ma = a.nest(), mb = b.nest();
const inner: any = { a: ma.deep(), b: mb.deep() }, outer: any = { a, b }, middle: any = { a: ma, b: mb };
for (const i of ["a", "b"]) for (const o of ["a", "b"]) {
  const I = inner[i], O = outer[o], M = middle[o], n = i + o + " ";
  show(n + "middle", () => [middle[i].has(O), middle[i].read(O)].join());
  for (const k of ["has", "read", "call", "get", "throwing", "field"]) { show(n + k, () => I[k](O)); show(n + k + " call", () => I[k].call(I, O)); }
  show(n + "write", () => [I.write(O, "w"), O.x].join());
  show(n + "set", () => [I.set(O, o), O.x].join());
  show(n + "middle of", () => I.middle(M));
  show(n + "both", () => I.both(O, M));
  show(n + "mixed", () => I.both(O, middle[i]));
  show(n + "later", () => I.later()(O, M));
  show(n + "reader", () => I.reader(O));
  show(n + "static", () => I.constructor.peek(O));
  show(n + "deeper", () => I.deeper().all(O, M, inner[o]));
  show(n + "borrowed", () => inner.a.read.call(inner.b, O));
  show(n + "plain", () => I.read({}));
}
