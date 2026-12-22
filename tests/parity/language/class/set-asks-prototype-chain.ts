// ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor: `this.k = v` asks the
// prototype chain while `k` is not own. An accessor found there takes the
// value and a non-writable data property refuses it: the object gains no own
// `k`, and a later read is the chain's. A class field is CreateDataProperty
// (7.3.5) and is own regardless.
class A { f(): string { return "A.f"; } }
class B { f(): string { return "B.f"; } }
let flag: any = new A();
const getterFn = function (): string { flag = new B(); return "getter"; };
const storedFn = function (): string { return "stored"; };
function report(name: string, o: any, key: string, call: () => string): void {
  flag = new A();
  const r = call();
  console.log(name + ": " + r + " " + flag.f() + " own=" + Object.hasOwn(o, key));
}

// 1. accessor defined on the parent prototype
class Base1 { s: any; constructor(s: any) { this.s = s; } }
Object.defineProperty(Base1.prototype, "v", { set(x: any) {}, get() { return getterFn; }, configurable: true });
class M1 extends Base1 { declare v: any; constructor(s: any) { super(s); this.v = storedFn; } }
const m1 = new M1(1);
report("defineProperty parent", m1, "v", () => m1.v());

// 2. accessor object put on the chain by setPrototypeOf
class Base2 { s: any; constructor(s: any) { this.s = s; } }
Object.setPrototypeOf(Base2.prototype, { get v() { return getterFn; }, set v(x: any) {} });
class M2 extends Base2 { declare v: any; constructor(s: any) { super(s); this.v = storedFn; } }
const m2 = new M2(1);
report("setPrototypeOf", m2, "v", () => m2.v());

// 3. the read as a value, then a call
const g1: any = new M1(2).v;
report("value call", m1, "v", () => g1());


// 5. a Proxy on the chain keeps the value in its set trap
class Base5 { constructor() {} }
Object.setPrototypeOf(Base5.prototype, new Proxy({}, { set() { return true; }, get(t: any, k: any) { return k === "v" ? getterFn : undefined; } }));
class M5 extends Base5 { declare v: any; constructor() { super(); this.v = storedFn; } }
const m5 = new M5();
report("proxy set trap", m5, "v", () => m5.v());

// 6. the getter's function defines a second accessor before the next class is built
class Base6 { q: any; constructor() { this.q = 1; } }
class M6 extends Base6 { declare v: any; constructor() { super(); this.v = storedFn; } }
class Base7 { s: any; constructor() { this.s = 1; } }
class M7 extends Base7 { declare v: any; constructor() { super(); this.v = storedFn; } }
Object.defineProperty(Base7.prototype, "v", { set(x: any) {}, get() { return function (): string { Object.defineProperty(Base6.prototype, "v", { set(x: any) {}, get() { return getterFn; }, configurable: true }); return "first"; }; }, configurable: true });
const m7 = new M7();
console.log("late definition: " + m7.v());
const m6 = new M6();
report("after late definition", m6, "v", () => m6.v());

// 7. non-writable data on the chain refuses the store
class Base8 { constructor() {} }
Object.defineProperty(Base8.prototype, "v", { value: getterFn, writable: false, configurable: true });
class M8 extends Base8 { declare v: any; constructor() { super(); try { this.v = storedFn; } catch (e) { console.log("refused: " + (e instanceof TypeError)); } } }
const m8 = new M8();
report("non-writable", m8, "v", () => m8.v());

// 8. value facts: the getter's value, not the stored number
class Base9 { constructor() {} }
Object.defineProperty(Base9.prototype, "n", { set(x: any) {}, get() { return 0; }, configurable: true });
class M9 extends Base9 { declare n: any; constructor() { super(); this.n = 5; } }
const m9 = new M9();
let tot = 0;
for (let i = 0; i < 4; i++) { tot += m9.n + 1; if (m9.n) tot += 100; }
console.log("number: " + tot + " " + typeof m9.n + " own=" + Object.hasOwn(m9, "n"));

// Controls: the store or the definition makes the own key.
class BaseC { constructor() {} }
Object.defineProperty(BaseC.prototype, "v", { set(x: any) {}, get() { return getterFn; }, configurable: true });
class C1 extends BaseC { v: any = storedFn; constructor() { super(); } }
const c1 = new C1();
report("class field", c1, "v", () => c1.v());
class BaseD { constructor() {} }
class D1 extends BaseD { declare v: any; constructor() { super(); this.v = storedFn; } }
const d1 = new D1();
Object.defineProperty(BaseD.prototype, "v", { set(x: any) {}, get() { return getterFn; }, configurable: true });
report("defined after the store", d1, "v", () => d1.v());
const lit: any = { __proto__: BaseC.prototype, v: storedFn };
report("literal member", lit, "v", () => lit.v());
