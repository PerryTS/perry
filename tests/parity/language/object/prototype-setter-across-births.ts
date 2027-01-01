let runs = 0;
class A { x = 1; }
class B { x: number; constructor() { this.x = 1; } }
const show = (n: string, r: any) => { console.log(n, runs, r); runs = 0; };
(Object.prototype as any).__defineSetter__("constructor", function (this: any, v: any) { runs++; });
{ const o: any = { a: 1, b: 2 }; o.constructor = 5; show("two keys", Object.keys(o).length); }
{ const o: any = {}; o.constructor = 5; show("empty", o.constructor); }
{ const o: any = { a: 1 }; o.b = 2; o.constructor = 5; o.c = 3; show("between", o.a + o.b + o.c); }
{ const o: any = { a: 1 }; for (let i = 0; i < 3; i++) o.constructor = i; show("loop", o.a); }
{ const o: any = { a: 1 }; o["constructor"] = 1; show("string key", o.a); }
{ const o: any = Object.create({ z: 1 }); o.constructor = 1; show("create", o.z); }
{ const o: any = Object.create(Object.prototype); o.constructor = 1; show("create op", Object.keys(o).length); }
{ const o: any = JSON.parse('{"a":1}'); o.constructor = 1; show("json", o.a); }
{ const o: any = { ...{ a: 1 } }; o.constructor = 1; show("spread", o.a); }
{ const o: any = Object.assign({}, { a: 1 }); o.constructor = 1; show("assign", o.a); }
{ const o: any = { a: 1 }; Object.assign(o, { constructor: 3 }); show("assign to", o.a); }
{ const o: any = { a: 1, constructor: 4 }; o.constructor = 5; show("own", o.constructor); }
{ const o: any = { a: 1 }; o.constructor ??= 5; show("nullish", o.a); }
{ const o: any = new A(); o.constructor = 5; show("class", o.constructor === 5); }
{ const o: any = new B(); o.constructor = 5; show("class 2", o.constructor === 5); }
{ const f = () => ({ a: 1 } as any); const o = f(); o.constructor = 5; show("returned", o.a); }
{ const o: any = { a: 1 }; const w = (q: any) => { q.constructor = 5; }; w(o); show("callee", o.a); }
{ class C { a = 1; go() { (this as any).constructor = 7; return 1; } } show("this", new C().go()); }
