// ECMA-262 13.3.6.1: `C.m(args)` evaluates the reference and reads `C.m`
// (GetValue) BEFORE it evaluates the arguments, and then calls the value that
// was read. An argument that replaces, deletes or relinks the method cannot
// change which function this call runs; a getter runs before the arguments; a
// value that is not callable throws after them.
const log: string[] = [];
const say = (s: string): void => {
  log.push(s);
};
function flush(title: string): void {
  console.log(title + ": " + log.join(" | "));
  log.length = 0;
}
function arg<T>(tag: string, v: T): T {
  say("arg " + tag);
  return v;
}
function attempt(f: () => unknown): void {
  try {
    say("= " + String(f()));
  } catch (e: any) {
    say(e.name + ": " + e.message);
  }
}
// Allocates enough to collect; what it returns is still needed afterwards.
function churn(tag: string): string {
  let keep: any[] = [];
  for (let i = 0; i < 60000; i++) {
    const o = { i, s: tag + i };
    if (i % 1000 === 0) keep.push(o);
  }
  return keep.length + tag;
}

// --- the method replaced by an argument
class A1 {
  static m(x: unknown): string {
    return "old:" + x + ":" + (this === A1);
  }
}
attempt(() => A1.m(((A1 as any).m = (x: unknown) => "new:" + x, 1)));
attempt(() => A1.m(2));
flush("replaced by an argument");

// --- the same, when the site's guard has hit before
class A2 {
  static m(x: unknown): string {
    return "old:" + x;
  }
}
for (let i = 0; i < 4; i++) {
  attempt(() => A2.m(i === 2 ? ((A2 as any).m = (x: unknown) => "new:" + x, i) : i));
}
flush("replaced after hits");

// --- twice: the read value is itself a replacement
class A3 {
  static m(x: unknown): string {
    return "old:" + x;
  }
}
(A3 as any).m = function (this: unknown, x: unknown) {
  return "one:" + x + ":" + (this === A3);
};
attempt(() => A3.m(((A3 as any).m = (x: unknown) => "two:" + x, 1)));
attempt(() => A3.m(2));
flush("replaced twice");

// --- replaced by defineProperty, and by an accessor
class B1 {
  static m(x: unknown): string {
    return "old:" + x;
  }
}
Object.defineProperty(B1, "m", { value: (x: unknown) => "defined:" + x, configurable: true, writable: true });
attempt(() => B1.m(arg("1", 1)));
Object.defineProperty(B1, "m", {
  configurable: true,
  get() {
    say("get " + (this === B1));
    return function (this: unknown, x: unknown) {
      return "got:" + x + ":" + (this === B1);
    };
  },
});
attempt(() => B1.m(arg("2", 2)));
attempt(() => B1.m((Object.defineProperty(B1, "m", { value: () => "late" }), arg("3", 3))));
attempt(() => B1.m(arg("4", 4)));
flush("defineProperty");

// --- an argument that installs an accessor does not run it
class B2 {
  static m(x: unknown): string {
    return "old:" + x;
  }
}
attempt(() =>
  B2.m(
    (Object.defineProperty(B2, "m", {
      get() {
        say("get");
        return () => "got";
      },
    }),
    1),
  ),
);
attempt(() => B2.m(arg("2", 2)));
flush("accessor installed by an argument");

// --- a declared static getter that returns a function
class G1 {
  static hits = 0;
  static get m(): (x: unknown) => string {
    say("get");
    G1.hits++;
    return (x) => "g:" + x;
  }
}
class G2 extends G1 {}
attempt(() => G1.m(arg("1", 1)));
attempt(() => G2.m(arg("2", 2)));
attempt(() => (G1 as any).m(arg("3", 3)));
say("hits " + G1.hits);
flush("static getter");

// --- a getter that throws: no argument runs
class G3 {
  static m(x: unknown): unknown {
    return x;
  }
}
Object.defineProperty(G3, "m", {
  get() {
    throw new RangeError("from the getter");
  },
});
attempt(() => G3.m(arg("1", 1)));
flush("getter throws");

// --- deleted by an argument, deleted before
class D1 {
  static m(x: unknown): string {
    return "old:" + x;
  }
}
attempt(() => D1.m((delete (D1 as any).m, 1)));
attempt(() => D1.m(arg("2", 2)));
attempt(() => D1.m(arg("3", 3)));
flush("deleted");

// --- not callable: the arguments run, then the TypeError
class N1 {
  static m(x: unknown): unknown {
    return x;
  }
}
for (const v of [undefined, null, 5, "text", true, {}, [1], Symbol("s")]) {
  (N1 as any).m = v;
  attempt(() => N1.m(arg(typeof v, 1)));
}
flush("not callable");
for (const v of [new Proxy({}, {}), new Map(), /x/, new N1(), Math]) {
  (N1 as any).m = v;
  attempt(() => N1.m(arg("object", 1)));
}
flush("not callable, more objects");
for (const v of [new Proxy((x: unknown) => "proxy:" + x, {}), Function.prototype, String, Math.max]) {
  (N1 as any).m = v;
  attempt(() => N1.m(arg("callable", 1)));
}
flush("callable values");

// --- own, inherited and overridden statics
class P1 {
  static who(x: unknown): string {
    return "P1.who:" + x + ":" + (this as any).name;
  }
  static own(x: unknown): string {
    return "P1.own:" + x + ":" + (this as any).name;
  }
}
class P2 extends P1 {
  static who(x: unknown): string {
    return "P2.who:" + x + ":" + super.who(x);
  }
}
class P3 extends P2 {}
attempt(() => P1.who(arg("1", 1)));
attempt(() => P2.who(arg("2", 2)));
attempt(() => P3.who(arg("3", 3)));
attempt(() => P3.own(arg("4", 4)));
flush("inherited");
attempt(() => P3.own(((P1 as any).own = (x: unknown) => "new P1.own:" + x, 5)));
attempt(() => P3.own(6));
attempt(() => P3.who(((P3 as any).who = (x: unknown) => "P3.who:" + x, 7)));
attempt(() => P3.who(8));
attempt(() => P3.who((delete (P3 as any).who, 9)));
attempt(() => P3.who(10));
flush("inherited, changed by an argument");

// --- an own undefined hides the inherited method
class U1 {
  static m(x: unknown): string {
    return "U1:" + x;
  }
}
class U2 extends U1 {}
(U2 as any).m = undefined;
attempt(() => U2.m(arg("1", 1)));
delete (U2 as any).m;
attempt(() => U2.m(arg("2", 2)));
flush("own undefined");

// --- a subclass relinked, before the call and by an argument
class R1 {
  static m(x: unknown): string {
    return "R1:" + x + ":" + (this as any).name;
  }
}
class R2 {
  static m(x: unknown): string {
    return "R2:" + x + ":" + (this as any).name;
  }
}
class R3 {}
class E1 extends R1 {}
attempt(() => E1.m((Object.setPrototypeOf(E1, R2), 1)));
attempt(() => E1.m((Object.setPrototypeOf(E1, R3), 2)));
attempt(() => E1.m(arg("3", 3)));
flush("relinked");

// --- arguments that throw
class T1 {
  static m(x: unknown): string {
    say("body");
    return "T1:" + x;
  }
}
const thrower = (): number => {
  throw new Error("argument");
};
attempt(() => T1.m(thrower()));
(T1 as any).m = (x: unknown) => "changed:" + x;
attempt(() => T1.m(thrower()));
attempt(() => T1.m(1));
(T1 as any).m = 7;
attempt(() => T1.m(thrower()));
flush("arguments throw");

// --- arguments that collect garbage
class C1 {
  static m(a: unknown, b?: unknown): string {
    return "C1:" + a + ":" + b;
  }
}
attempt(() => C1.m(churn("a"), churn("b")));
(() => {
  const big = { text: "held" };
  (C1 as any).m = (a: unknown, b: unknown) => big.text + ":" + a + ":" + b;
})();
attempt(() => C1.m(churn("c"), churn("d")));
attempt(() => C1.m(((C1 as any).m = null, churn("e")), churn("f")));
Object.defineProperty(C1, "m", {
  configurable: true,
  get() {
    const fresh = { text: churn("g") };
    return (a: unknown, b: unknown) => fresh.text + ":" + a + ":" + b;
  },
});
attempt(() => C1.m(churn("h"), (delete (C1 as any).m, churn("i"))));
attempt(() => C1.m(churn("j")));
flush("arguments collect");

// --- spread arguments
class S1 {
  static m(...xs: unknown[]): string {
    return "old:" + xs.join(",");
  }
}
const seq = function* (): Generator<number> {
  say("spread");
  (S1 as any).m = (...xs: unknown[]) => "new:" + xs.join(",");
  yield 1;
  yield 2;
};
attempt(() => S1.m(0, ...seq()));
attempt(() => S1.m(0, ...[3, 4]));
flush("spread");

// --- fewer and more arguments than declared, a default, a rest, `arguments`
class W1 {
  static d(a: unknown, b: unknown = "dflt"): string {
    return a + "/" + b;
  }
  static r(a: unknown, ...rest: unknown[]): string {
    return a + "/" + rest.join("+");
  }
  static n(): string {
    return arguments.length + ":" + Array.from(arguments).join("+");
  }
}
const shapes = (): void => {
  attempt(() => W1.d(1));
  attempt(() => (W1 as any).d(1, 2, arg("extra", 3)));
  attempt(() => W1.r(1, 2, 3));
  attempt(() => (W1 as any).r());
  attempt(() => (W1 as any).n(1, 2, 3));
};
shapes();
flush("shapes, direct");
(W1 as any).d = W1.d;
(W1 as any).r = W1.r.bind(W1);
{
  const n = W1.n;
  (W1 as any).n = function () {
    return "wrapped " + n.apply(this, arguments as any);
  };
}
shapes();
flush("shapes, replaced");

// --- a static arrow field, a static function field
class F1 {
  static tag = "F1";
  static arrow = (x: unknown): string => "arrow:" + x + ":" + this.tag;
  static fn = function (this: any, x: unknown): string {
    return "fn:" + x + ":" + this.tag;
  };
}
class F2 extends F1 {
  static tag = "F2";
}
attempt(() => F1.arrow(((F1 as any).arrow = () => "late", 1)));
attempt(() => F1.arrow(2));
attempt(() => F1.fn(arg("3", 3)));
attempt(() => F2.fn(arg("4", 4)));
attempt(() => F2.fn(((F2 as any).fn = () => "late", 5)));
attempt(() => F2.fn(6));
flush("static fields");

// --- a static added after the class body
class L1 {}
(L1 as any).m = function (this: unknown, x: unknown) {
  return "added:" + x + ":" + (this === L1);
};
attempt(() => (L1 as any).m(((L1 as any).m = () => "late", 1)));
attempt(() => (L1 as any).m(2));
attempt(() => (L1 as any).missing(arg("3", 3)));
flush("static added later");

// --- through a class value
class V1 {
  static m(x: unknown): string {
    return "V1:" + x + ":" + (this as any).name;
  }
}
class V2 extends V1 {}
const K: any = V1;
attempt(() => K.m(((V1 as any).m = (x: unknown) => "new:" + x, 1)));
attempt(() => K.m(2));
const byValue = (C: any, x: () => unknown): void => attempt(() => C.m(x()));
byValue(V1, () => arg("3", 3));
byValue(V2, () => ((V2 as any).m = () => "V2 late", 4));
byValue(V2, () => 5);
delete (V1 as any).m;
delete (V2 as any).m;
byValue(V2, () => arg("6", 6));
attempt(() => K.m(arg("7", 7)));
flush("class value");

const Expr1 = class {
  static m(x: unknown): string {
    return "expr:" + x;
  }
};
attempt(() => Expr1.m(((Expr1 as any).m = (x: unknown) => "new:" + x, 1)));
attempt(() => Expr1.m(2));
delete (Expr1 as any).m;
attempt(() => Expr1.m(arg("3", 3)));
flush("class expression");

function make(tag: string) {
  return class {
    static tag = tag;
    static m(x: unknown): string {
      return this.tag + ":" + x;
    }
  };
}
const M1 = make("one");
const M2 = make("two");
attempt(() => M1.m(((M1 as any).m = (x: unknown) => "new:" + x, 1)));
attempt(() => M1.m(2));
attempt(() => M2.m(arg("3", 3)));
flush("class factory");

// --- a class declared in a function, twice under one name
function first(): void {
  class Z {
    static m(x: unknown): string {
      return "first:" + x;
    }
  }
  attempt(() => Z.m(((Z as any).m = (x: unknown) => "first new:" + x, 1)));
  attempt(() => Z.m(2));
  delete (Z as any).m;
  attempt(() => Z.m(3));
}
function second(): void {
  class Z {
    static m(x: unknown): string {
      return "second:" + x;
    }
  }
  attempt(() => Z.m(((Z as any).m = (x: unknown) => "second new:" + x, 1)));
  attempt(() => Z.m(2));
  delete (Z as any).m;
  attempt(() => Z.m(3));
}
first();
second();
flush("local classes");

// --- optional calls
class O1 {
  static m(x: unknown): string {
    return "O1:" + x;
  }
}
attempt(() => (O1 as any).m?.(((O1 as any).m = () => "late", 1)));
attempt(() => (O1 as any).m?.(arg("2", 2)));
(O1 as any).m = undefined;
attempt(() => (O1 as any).m?.(arg("3", 3)));
attempt(() => (O1 as any)?.none?.(arg("4", 4)));
(O1 as any).m = 1;
attempt(() => (O1 as any).m?.(arg("5", 5)));
flush("optional");

// --- static private methods keep their brand
class Q1 {
  static #p(x: unknown): string {
    return "private:" + x + ":" + (this === Q1);
  }
  static run(x: unknown): string {
    return Q1.#p(x);
  }
  static on(C: any, x: unknown): string {
    return C.#p(x);
  }
}
class Q2 extends Q1 {}
attempt(() => Q1.run(arg("1", 1)));
attempt(() => Q2.run(arg("2", 2)));
attempt(() => Q1.on(Q1, 3));
attempt(() => {
  try {
    return Q1.on(Q2, arg("4", 4));
  } catch (e: any) {
    return e.name;
  }
});
flush("static private");

// --- nested: the inner call changes the outer method
class X1 {
  static m(x: unknown): string {
    return "m(" + x + ")";
  }
  static swap(x: unknown): unknown {
    X1.m = (y: unknown) => "swapped(" + y + ")";
    return x;
  }
}
attempt(() => X1.m(X1.m(X1.swap(1))));
attempt(() => X1.m(X1.m(2)));
flush("nested");

// --- `this` calls inside the class
class H1 {
  static m(x: unknown): string {
    return "H1.m:" + x;
  }
  static viaThis(): string {
    return this.m((((this as any).m = (y: unknown) => "late:" + y), 1));
  }
}
class H2 extends H1 {}
attempt(() => H2.viaThis());
attempt(() => H2.viaThis());
attempt(() => H1.m(3));
flush("this.m");

// --- async and generator statics
class Y1 {
  static async a(x: unknown): Promise<string> {
    await null;
    return "async:" + x + ":" + (this === Y1);
  }
  static *g(x: unknown): Generator<string> {
    yield "gen:" + x + ":" + (this === Y1);
  }
  static async *ag(x: unknown): AsyncGenerator<string> {
    yield "asyncgen:" + x + ":" + (this === Y1);
  }
}
async function main(): Promise<void> {
  say(await Y1.a(((Y1 as any).a = async (x: unknown) => "late:" + x, 1)));
  say(await Y1.a(2));
  say([...Y1.g(((Y1 as any).g = function* (x: unknown) { yield "late:" + x; }, 3))].join());
  say([...Y1.g(4)].join());
  for await (const v of Y1.ag(((Y1 as any).ag = async function* (x: unknown) { yield "late:" + x; }, 5))) say(v);
  for await (const v of Y1.ag(6)) say(v);
  delete (Y1 as any).a;
  attempt(() => Y1.a(arg("7", 7)));
  flush("async and generators");
}
main();
