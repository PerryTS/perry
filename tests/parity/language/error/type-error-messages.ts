// The text of common TypeErrors names the expression or the value.
const run = (n: string, f: () => any) => {
  try { f(); console.log(n, "no error"); } catch (e: any) { console.log(n, e.name + ": " + e.message, e.code); }
};
const P: any = Promise, value: any = 5, obj: any = { a: 1, n: 3 }, und: any = undefined, nul: any = null;
run("p0", () => new P()); run("p1", () => new P({})); run("p2", () => new P("s")); run("p3", () => new P(null));
run("p4", () => new P([1])); run("p5", () => P()); run("p6", () => P.call({}, () => {})); run("p7", () => new P(Symbol("q")));
run("p8", () => Reflect.construct(P, [])); run("p9", () => new (Promise as any)()); run("p10", () => new Promise(5 as any));
run("p11", () => new Promise(1e-320 as any));
class Sub extends Promise<any> { constructor(x: any) { super(x); } } run("p12", () => new Sub(4));
run("i0", () => { for (const x of value) x; }); run("i1", () => { for (const x of obj) x; });
run("i2", () => { for (const x of obj.n) x; }); run("i3", () => [...obj]); run("i4", () => [...obj.a]);
run("i5", () => [1, ...obj]); run("i6", () => { const [a] = obj; a; }); run("i7", () => { for (const x of und) x; });
run("i8", () => { const [a] = nul; a; }); run("i9", () => { for (const [x] of obj.a) x; });
run("i10", () => { for (const x of obj.missing) x; });
run("i11", () => { const local = { b: 2 } as any; for (const x of local.b) x; });
run("i12", () => ((p: any) => { for (const [x] of p.q.r) x; })({ q: { r: 1 } }));
run("n0", () => new value()); run("n1", () => new obj()); run("n2", () => new obj.a()); run("n3", () => new und());
run("n4", () => new nul()); const arrow: any = () => {}; run("n5", () => new arrow());
run("n6", () => new ((() => {}) as any)()); run("n7", () => new obj.missing());
run("n8", () => new (parseInt as any)("1"));
class Z {}
const fixed = (x: any) => () => Object.setPrototypeOf(Object.preventExtensions(x), x === null ? {} : Z.prototype);
run("e0", fixed([1])); run("e1", fixed({})); run("e2", fixed(() => {})); run("e3", fixed(new Map()));
run("e4", fixed(new Date())); run("e5", fixed(/a/)); run("e6", fixed(new Uint8Array(1))); run("e7", fixed(new Error("m")));
run("e8", fixed(new (class K {})()));
run("x0", () => { class X extends und {} }); run("x1", () => { class X extends value {} });
run("x2", () => { class X extends arrow {} }); run("x3", () => { class X extends ("s" as any) {} });
run("c0", () => (Uint8Array as any)()); run("c1", () => (ArrayBuffer as any)()); run("c2", () => (DataView as any)());
run("c3", () => (Map as any)());
