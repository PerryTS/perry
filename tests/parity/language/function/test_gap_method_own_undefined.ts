// A method read that answers `undefined` is an answer, not an absent key
// ([[Get]], ECMA-262 10.1.8.1): an own `undefined` hides the inherited method,
// and a getter that returned `undefined` has run and does not run again.
const out: string[] = [];
const say = (s: string): void => {
  out.push(s);
};
const attempt = (name: string, f: () => unknown): void => {
  let r: string;
  try {
    r = "= " + String(f());
  } catch (e) {
    r = String(e);
  }
  console.log(name + ": " + out.splice(0).concat(r).join(" | "));
};

// --- an own undefined on a function
function f(this: unknown, x: unknown): string {
  return "f:" + x;
}
attempt("f.call", () => f.call({}, 1));
(f as any).call = undefined;
attempt("f.call = undefined", () => f.call({}, 1));
attempt("read", () => (f as any).call);
delete (f as any).call;
attempt("deleted", () => f.call({}, 2));

function g(x: unknown): string {
  return "g:" + x;
}
Object.defineProperty(g, "apply", {
  configurable: true,
  get() {
    say("get apply");
    return undefined;
  },
});
attempt("own getter", () => g.apply({}, [1]));
delete (g as any).apply;
attempt("own getter deleted", () => g.apply({}, [2]));

const arrow: any = (x: unknown) => "arrow:" + x;
arrow.bind = undefined;
arrow.toString = undefined;
attempt("bind", () => arrow.bind(null));
attempt("toString", () => arrow.toString());
attempt("call stays", () => arrow.call(null, 3));

// --- an own undefined on a class function object, and between two classes
class A {
  static m(x: unknown): string {
    return "A:" + x;
  }
}
class B extends A {}
class C extends B {}
const c: any = C;
attempt("inherited", () => c.m(1));
(B as any).m = undefined;
attempt("undefined in between", () => c.m(2));
attempt("undefined in between, C.m", () => C.m(3));
delete (B as any).m;
attempt("deleted in between", () => c.m(4));

// --- an own undefined on a weak collection
const w: any = new WeakMap();
w.get = undefined;
attempt("weak own undefined", () => w.get({}));
delete w.get;
attempt("weak deleted", () => w.get({}));

// --- a getter that returns undefined runs once
const protoGetter = (tag: string): object => ({
  get z() {
    say("get " + tag);
    return undefined;
  },
});
const fn: any = function () {};
Object.setPrototypeOf(fn, protoGetter("function"));
attempt("function, inherited getter", () => fn.z(1));
class S {
  static get z(): any {
    say("get static");
    return undefined;
  }
}
class T extends S {}
attempt("class, inherited getter", () => (T as any).z(1));

// --- the error names the callee when a builtin's own key holds no function
const m: any = new Map();
m.get = undefined;
attempt("map undefined", () => m.get(1));
m.get = { not: "callable" };
attempt("map object", () => m.get(1));
delete m.get;
attempt("map deleted", () => m.get(1));
const list: any = [1, 2];
list.join = undefined;
attempt("array undefined", () => {
  try {
    return list.join("-");
  } catch (e) {
    return "throws " + (e instanceof TypeError);
  }
});
