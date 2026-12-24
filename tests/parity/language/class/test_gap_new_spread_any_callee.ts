// `new <callee>(...args)` spreads for every callee: `this`, a cast, a
// conditional, a top-level function, and `Reflect.construct` with a list
// literal (ECMA-262 13.3.5.1.1, 28.1.2).
class C {
  first: any;
  count: number;
  constructor(...args: any[]) {
    this.first = args[0];
    this.count = args.length;
  }
  static make(...args: any[]): any {
    return new this(...args);
  }
  static cast(...args: any[]): any {
    return new (this as any)(0, ...args, ...args);
  }
  static later = (...args: any[]): any => new this(...args);
}
class D extends C {}
function F(this: any, a: any, b: any) {
  this.first = a;
  this.count = arguments.length;
}
const show = (o: any) => console.log(o.constructor.name, o.first, o.count);
const xs: any[] = ["a", "b"];
show(C.make(...xs));
show(D.make(...xs));
show(D.cast(...xs));
show(D.later(...xs));
show(D.make(...[]));
show(new (F as any)(...xs));
show(new (xs.length > 1 ? C : D)(...xs));
function local(tag: string, ...args: any[]) {
  class L extends C {
    first = tag + args.length;
    static make(...more: any[]): any {
      return new this(...more);
    }
  }
  show(L.make(...args));
}
local("t", 1, 2, 3);
show(Reflect.construct(C, [...xs]));
show(Reflect.construct(C, [0, ...xs]));
show(Reflect.construct(C, [, 1]));
const log: string[] = [];
const iterable = {
  *[Symbol.iterator]() {
    log.push("first");
    yield 1;
    log.push("second");
    yield 2;
  },
};
show(new (F as any)(...iterable));
console.log(log.join(" "));
try {
  new (F as any)(...(5 as any));
} catch (e: any) {
  console.log(e instanceof TypeError);
}
export {};
