// Regression test for #5127: an `Error` subclass that forwards options via `super(message,
// options)` dropped the ES2022 `cause` — `this.cause` was `undefined` afterward, even though a
// plain `new Error(msg, { cause })` (no subclass) worked.
class AppError extends Error {
  constructor(msg: string, opts?: ErrorOptions) { super(msg, opts); this.name = "AppError"; }
}
const e = new AppError("high-level", { cause: new TypeError("low-level") });
console.log(e.message, (e.cause as Error)?.message);
console.log(e.name, e instanceof Error);
// `cause` is a non-enumerable own property (Node semantics).
console.log(Object.keys(e).includes("cause"), Object.prototype.hasOwnProperty.call(e, "cause"));

// Plain (non-subclass) Error with cause still works.
const p = new Error("m", { cause: 42 });
console.log(p.cause);

// No options forwarded => no cause.
class B extends Error { constructor(m: string){ super(m); } }
console.log(new B("x").cause);
