// Code between two stores of one constructor may redefine, freeze or delete
// the key the second one stores.
const acc = (o: any): any => { Object.defineProperty(o, "b", { get() { return "acc"; }, set(v) { log.push("set " + String(v)); }, configurable: true, enumerable: true }); return 7; };
const frz = (o: any): any => { Object.freeze(o); return 7; };
const ro = (o: any): any => { Object.defineProperty(o, "b", { value: "ro", writable: false, configurable: true }); return 7; };
const del = (o: any): any => { delete o.b; return 7; };
let log: string[] = [];
let act: (o: any) => any = acc;
const g = () => 7;
function show(name: string, make: () => any) {
  for (const [n, a] of [["acc", acc], ["frz", frz], ["ro", ro], ["del", del]] as any) {
    act = a; log = [];
    let r: string;
    try { const o = make(); r = JSON.stringify([o.a, o.b, Object.keys(o)]); } catch (e: any) { r = e.constructor.name; }
    console.log(name, n, r, log.join());
  }
}
// function constructors
function Comma(this: any) { this.a = 1; this.b = 2; this.a = g(), act(this), this.b = 3; }
function Nested(this: any) { this.a = 1; this.b = 2; this.c = (this.a = 5, act(this), this.b = 3); }
function NestedCall(this: any) { this.a = 1; this.b = 2; this.c = g2(this.a = 5, act(this), this.b = 3); }
function g2(...x: any[]) { return x.length; }
function Cond(this: any) { this.a = 1; this.b = 2; this.a = 5, act(this) ? (this.b = 3) : 0; }
function Logic(this: any) { this.a = 1; this.b = 2; (this.a = 5) && act(this) && (this.b = 3); }
function Getter(this: any) { this.a = 1; this.b = 2; this.a = 5, box(this).v, this.b = 3; }
const box = (o: any) => ({ get v() { return act(o); }, valueOf() { return act(o); }, toString() { return String(act(o)); }, *[Symbol.iterator]() { yield act(o); } });
function ValueOf(this: any) { const x: any = box(this); this.a = 1; this.b = 2; this.a = 5, +x, this.b = 3; }
function Tmpl(this: any) { const x: any = box(this); this.a = 1; this.b = 2; this.a = 5, `${x}`, this.b = 3; }
function Tag(this: any) { this.a = 1; this.b = 2; this.a = 5, tag`${this}`, this.b = 3; }
const tag = (_: any, o: any) => act(o);
function Spread(this: any) { const x: any = box(this); this.a = 1; this.b = 2; this.a = 5, [...x], this.b = 3; }
function Compound(this: any) { this.a = 1; this.b = 2; this.a = 5, this.a += act(this), this.b = 3; }
function Setter(this: any) { this.a = 1; this.b = 2; this.zz = 1; this.b = 3; }
Setter.prototype = { set zz(v: any) { act(this); } };
function Args(this: any, x: any = 1) { this.a = x; this.b = 2; this.a = 5, ((y: any = act(this)) => y)(), this.b = 3; }
function Chain(this: any) { this.a = 1; this.b = 2; this.b = this.a = act(this); }
function Ternary(this: any) { this.a = 1; this.b = 2; this.a = this.c ? 1 : (act(this), 5); this.b = 3; }
show("Comma", () => new (Comma as any)());
show("Nested", () => new (Nested as any)());
show("NestedCall", () => new (NestedCall as any)());
show("Cond", () => new (Cond as any)());
show("Logic", () => new (Logic as any)());
show("Getter", () => new (Getter as any)());
show("ValueOf", () => new (ValueOf as any)());
show("Tmpl", () => new (Tmpl as any)());
show("Tag", () => new (Tag as any)());
show("Spread", () => new (Spread as any)());
show("Compound", () => new (Compound as any)());
show("Setter", () => new (Setter as any)());
show("Args", () => new (Args as any)());
show("Chain", () => new (Chain as any)());
show("Ternary", () => new (Ternary as any)());
function NestedFresh(this: any) { this.a = 1; this.b = 2; this.c = (this.a = g(), act(this), this.b = 3); }
function ArgsFresh(this: any) { this.a = 1; this.b = 2; this.c = 0; g2((this.a = g(), 1), act(this), (this.b = 3, 1)); }
show("NestedFresh", () => new (NestedFresh as any)());
show("ArgsFresh", () => new (ArgsFresh as any)());

// Values of each kind over a key that became an accessor.
function Kind(this: any, v: any) { this.a = 1; this.b = 2; this.a = g(), acc(this), this.b = v; }
function List(this: any, x: any, y: any) { this.a = 1; this.b = 2; this.a = g(), acc(this), this.b = [x, 0, y, 0]; }
log = [];
const kinds: any[] = [2.5, "text", () => "called", { b: 1 }, [1, 2], null, undefined, true, 10n];
for (const v of kinds) { const o = new (Kind as any)(v); console.log(typeof v, o.b, Object.getOwnPropertyDescriptor(o, "b")!.get!.name); }
for (const o of [new (List as any)(() => "called", 0), new (List as any)(0, 0.5), new (List as any)(0, () => "called")]) console.log(o.b, Object.keys(o).join());
console.log(log.length);

// A key that came back with another kind of value.
const again = (o: any, v: any) => { delete o.b; o.b = v; };
function Back(this: any, first: any, second: any) { this.a = 1; this.b = 2; this.a = g(), again(this, first), this.b = second; }
const pairs: any[] = [[1.5, "text"], [1, { k: 1 }], [() => 1, () => 2], [() => 1, 5], ["text", 0.5]];
for (const [x, y] of pairs) {
  const o = new (Back as any)(x, y);
  console.log(typeof x, typeof o.b, typeof o.b === "function" ? o.b() : o.b, Object.keys(o).join());
}

// class constructors
class CSetter { a: any; b: any; set zz(v: any) { act(this); } constructor() { this.a = 1; this.zz = 1; this.b = 3; } }
class CSetter2 { set zz(v: any) { act(this); } constructor() { const t: any = this; (this as any).a = 1; this.zz = 1; (this as any).b = 3; } }
class CNested { a: any; b: any; c: any; constructor() { this.a = 1; this.b = 2; this.c = (this.a = 5, act(this), this.b = 3); } }
class CComma { a: any; b: any; constructor() { this.a = 1; this.b = 2; this.a = 5, act(this), this.b = 3; } }
class CPriv { a: any = 1; #p: any = act(this); b: any = 3; p() { return this.#p; } }
class CComp { a: any = 1; [String("k")]: any = act(this); b: any = 3; }
class CField { a: any = 1; c: any = act(this); b: any = 3; }
class CBase { a: any; constructor() { this.a = 1; act(this); } }
class CSub extends CBase { b: any = 3; constructor() { super(); (this as any).a = 4; } }
class CSub2 extends CBase { constructor() { super(), (this as any).a = 4, act(this), (this as any).b = 3; } }
show("CSetter", () => new CSetter());
show("CSetter2", () => new CSetter2());
show("CNested", () => new CNested());
show("CComma", () => new CComma());
show("CPriv", () => new CPriv());
show("CComp", () => new CComp());
show("CField", () => new CField());
show("CSub", () => new CSub());
show("CSub2", () => new CSub2());

// The code between belongs to a loop, a switch or a block.
function redefine(o: any) { Object.defineProperty(o, "b", { get() { return "acc"; }, set(v) {}, configurable: true }); return true; }
function boom(o: any): any { redefine(o); throw 1; }
function For(this: any) { this.a = 1; this.b = 2; for (this.a = g(); redefine(this); ) { this.b = 3; break; } }
function ForUpd(this: any) { this.a = 1; this.b = 2; for (let i = 0; i < 2; redefine(this), i++) { this.a = g(); this.b = 3; } }
function DoWhile(this: any) { this.a = 1; this.b = 2; let i = 0; do { this.b = 3; this.a = g(); } while (redefine(this) && i++ < 1); }
function Switch(this: any, x: any) { this.a = 1; this.b = 2; switch (x) { case 0: this.a = g(); case redefine(this): this.b = 3; } }
function Finally(this: any) { this.a = 1; this.b = 2; try { this.a = g(); } finally { this.b = 3; } }
function Catch(this: any) { this.a = 1; this.b = 2; try { this.a = g(); boom(this); } catch { this.b = 3; } }
function Label(this: any) { this.a = 1; this.b = 2; x: { this.a = g(); if (redefine(this)) break x; } this.b = 3; }
function ForOf(this: any) { this.a = 1; this.b = 2; for (this.c of [1, 2]) { this.b = 3; redefine(this); } }
class CFor { a: any = 1; b: any = 2; constructor() { for (this.a = g(); redefine(this); ) { this.b = 3; break; } } }
class CDo { a: any; b: any; constructor() { this.a = 1; this.b = 2; let i = 0; do { this.b = 3; this.a = g(); } while (redefine(this) && i++ < 1); } }
const t = (n: string, f: () => any) => { let r; try { const o = f(); r = String(o.b) + " " + Object.keys(o); } catch (e) { r = "threw " + e; } console.log(n, r); };
t("For", () => new (For as any)()); t("ForUpd", () => new (ForUpd as any)()); t("DoWhile", () => new (DoWhile as any)());
t("Switch", () => new (Switch as any)(0)); t("Switch1", () => new (Switch as any)(true)); t("Finally", () => new (Finally as any)());
t("Catch", () => new (Catch as any)()); t("Label", () => new (Label as any)()); t("ForOf", () => new (ForOf as any)());
t("CFor", () => new CFor()); t("CDo", () => new CDo());
export {};
