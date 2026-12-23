// A [[Get]] a specification step performs runs the program's getter, which
// may write any field: `Get(C, "prototype")` of OrdinaryHasInstance (ECMA-262
// 7.3.22 step 4), and of `concat` the argument's @@isConcatSpreadable
// (23.1.3.2.1), `length` (23.1.3.2 step 5.b.ii) and index HasProperty
// (5.b.iv.2). Each case reads a field typed by its other writes before and
// after the step.
class Box {
  v: any = 1;
  get() {
    return this.v;
  }
}
function getter(b: Box, r: any) {
  return { configurable: true, get() { b.v = "text"; return r; } };
}

const b1 = new Box();
const arrow: any = () => 0;
Object.defineProperty(arrow, "prototype", getter(b1, Object.prototype));
console.log(b1.get() + 1, ({} as any) instanceof arrow, b1.get() + 1);

class Box2 { v: any = 1; get() { return this.v; } }
const b2 = new Box2();
const method: any = ({ m() {} } as any).m;
Object.defineProperty(method, "prototype", { get() { b2.v = "text"; return Array.prototype; } });
console.log(b2.get() + 1, (Function.prototype as any)[Symbol.hasInstance].call(method, []), b2.get() + 1);

class Box3 { v: any = 1; get() { return this.v; } }
const b3 = new Box3();
const flagged: any = { get [Symbol.isConcatSpreadable]() { b3.v = "text"; return false; } };
console.log(b3.get() + 1, ([] as any[]).concat(flagged).length, b3.get() + 1);

class Box4 { v: any = 1; get() { return this.v; } }
const b4 = new Box4();
const sized: any = { [Symbol.isConcatSpreadable]: true, 0: 5, get length() { b4.v = "text"; return 1; } };
console.log(b4.get() + 1, [1].concat([2], sized).join(), b4.get() + 1);

class Box5 { v: any = 1; get() { return this.v; } }
const b5 = new Box5();
const proxied: any = new Proxy([5], { has(t: any, k: any) { b5.v = "text"; return k in t; } });
console.log(b5.get() + 1, ([] as any[]).concat(proxied).join(), b5.get() + 1);

class Box6 { v: any = 1; get() { return this.v; } }
const b6 = new Box6();
const counted: any = { [Symbol.isConcatSpreadable]: true, 0: 5, length: { valueOf() { b6.v = "text"; return 1; } } };
console.log(b6.get() + 1, [1].concat(counted).join(), b6.get() + 1);

class Box7 { v: any = 1; get() { return this.v; } }
const b7 = new Box7();
const later: any = async () => 0;
Object.defineProperty(later, "prototype", { get() { b7.v = "text"; return Object.prototype; } });
console.log(b7.get() + 1, ({} as any) instanceof later, b7.get() + 1);

class Box8 { v: any = 1; get() { return this.v; } }
const b8 = new Box8();
const parent: any = () => 0;
Object.defineProperty(parent, "prototype", { get() { b8.v = "text"; return Object.prototype; } });
const heir: any = () => 0;
Object.setPrototypeOf(heir, parent);
console.log(b8.get() + 1, ({} as any) instanceof heir, b8.get() + 1);

class Box9 { v: any = 1; get() { return this.v; } }
const b9 = new Box9();
const right: any = () => 0;
Object.defineProperty(right, "prototype", { get() { b9.v = "text"; return Object.prototype; } });
console.log(b9.get() + 1, right[Symbol.hasInstance]({}), b9.get() + 1);
