// R-DEL-HOLE: Object.defineProperty after a delete (a data definition, an
// accessor), on the deleted key and on another key.
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rc(o: any) { return o.c; }
function show(t: string, o: any) { console.log(t, ra(o), rb(o), rc(o), Object.keys(o).join(","), JSON.stringify(o)); }
const o = mk(1), p = mk(2), q = mk(3), r = mk(4);
delete o.b;
Object.defineProperty(o, "b", { value: 50, enumerable: false, writable: false, configurable: true });
function setB(x: any) { "use strict"; try { x.b = 1; return "stored"; } catch (e: any) { return e.constructor.name; } }
show("o", o); console.log(setB(o)); show("o", o);
delete p.a; let hits = 0;
Object.defineProperty(p, "a", { get() { hits++; return 70 + hits; }, enumerable: true, configurable: true });
show("p", p); show("p", p); console.log(hits);
delete q.c;
Object.defineProperty(q, "a", { value: 9, enumerable: true, writable: true, configurable: false });
show("q", q); console.log(Reflect.deleteProperty(q, "a")); q.c = 1; show("q", q);
delete p.a; show("p", p); p.a = 5; show("p", p);
show("r", r);
