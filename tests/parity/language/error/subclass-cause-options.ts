// An Error subclass that forwards `super(message, options)`, or relies on the
// default derived constructor, installs `cause` as ECMA-262 InstallErrorCause
// (20.5.8.1) does: HasProperty(options, "cause") first, Get only when it is
// true, and an own `cause` even when its value is undefined (#16248).
class Explicit extends Error {
  constructor(m: string, o?: any) { super(m, o); }
}
class Defaulted extends Error {}
class TypeSub extends TypeError {
  constructor(m: string, o?: any) { super(m, o); }
}
class RangeDefaulted extends RangeError {}

const own = (e: object) => Object.prototype.hasOwnProperty.call(e, "cause");
const trace: string[] = [];
const noCause = new Proxy({}, {
  has(_t, k) { trace.push("has " + String(k)); return false; },
  get(_t, k) { trace.push("get " + String(k)); throw new Error("get must not run"); },
});
const withCause = new Proxy({}, {
  has(_t, k) { trace.push("has " + String(k)); return k === "cause"; },
  get(_t, k) { trace.push("get " + String(k)); return k === "cause" ? "c" : undefined; },
});

const ctors: any[] = [Explicit, Defaulted, TypeSub, RangeDefaulted];
for (const C of ctors) {
  trace.length = 0;
  try {
    const e = new C("m", noCause);
    console.log(C.name, "absent:", own(e), "cause" in e, trace.join(","));
  } catch (err) {
    console.log(C.name, "absent threw:", (err as Error).message, trace.join(","));
  }
  trace.length = 0;
  const p = new C("m", withCause);
  console.log(C.name, "present:", own(p), p.cause, trace.join(","));
  const u = new C("m", { cause: undefined });
  console.log(C.name, "undefined:", own(u), u.cause, "cause" in u, Object.keys(u).includes("cause"));
  const inherited = new C("m", Object.create({ cause: 0 }));
  console.log(C.name, "inherited:", own(inherited), inherited.cause);
  console.log(C.name, "none:", own(new C("m")), own(new C("m", {})), own(new C("m", 5)), own(new C("m", null)));
  console.log(C.name, "value:", new C("m", { cause: 1 }).cause, u instanceof C, u instanceof Error, u.message);
}

// `cause` is defined as an own data property, so an inherited `cause`
// setter never runs.
class Guarded extends Error {
  constructor(m: string, o?: any) { super(m, o); }
  set cause(_v: any) { throw new Error("setter ran"); }
}
for (const opts of [{ cause: undefined }, { cause: 1 }]) {
  try {
    const g = new Guarded("m", opts);
    const d = Object.getOwnPropertyDescriptor(g, "cause")!;
    console.log("Guarded:", own(g), d.value, d.writable, d.enumerable, d.configurable);
  } catch (err) {
    console.log("Guarded threw:", (err as Error).message);
  }
}
