// Called without `new`, AggregateError and the NativeError constructors
// construct as `new` does (ECMA-262 20.5.6.1.1, 20.5.7.1.1), `options.cause`
// included.
const AE: any = AggregateError;
const a = AE([1, 2], "m", { cause: "c" });
console.log(typeof a, a instanceof AggregateError, a instanceof Error, a.errors, a.message, a.cause, String(a));
const empty = AggregateError([]);
console.log(empty instanceof AggregateError, empty.errors.length, JSON.stringify(empty.message), empty.name);
console.log(AggregateError(new Set(["x"]), "set").errors);
console.log(Reflect.apply(AggregateError as any, undefined, [[1], "r"]).message);
console.log((AggregateError as any).call(null, [2], "c").errors);
try {
  AE(undefined);
} catch (e: any) {
  console.log(e instanceof TypeError);
}
console.log(AggregateError.length);

const ctors: any[] = [Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError];
for (const C of ctors) {
  const e = C("msg", { cause: C.name });
  console.log(C.name, e instanceof C, e.message, e.cause, "cause" in C("x"), C.length);
}
console.log(Error("plain", { cause: 0 }).cause, TypeError("t", {}).hasOwnProperty("cause"));

// InstallErrorCause runs HasProperty before Get: an options object that does
// not have `cause` is never read, and one that has it installs it, even undefined.
const trace: string[] = [];
const noCause = new Proxy({}, {
  has(_t, k) { trace.push("has " + String(k)); return false; },
  get(_t, k) { trace.push("get " + String(k)); throw new Error("get must not run"); },
});
for (const C of ctors) {
  trace.length = 0;
  const called = C("p", noCause);
  const constructed = new C("p", noCause);
  console.log(C.name, "cause" in called, "cause" in constructed, trace.join(","));
}
trace.length = 0;
console.log("cause" in AE([], "p", noCause), trace.join(","));
const undefCause = TypeError("u", { cause: undefined });
const own = (e: any) => Object.prototype.hasOwnProperty.call(e, "cause");
console.log(own(undefCause), undefCause.cause, own(new RangeError("u", { cause: undefined })));
// `in` is HasProperty: an own `cause` holding undefined is present (#16247).
const newUndef = new TypeError("u", { cause: undefined });
const aggUndef = new AggregateError([], "m", { cause: undefined });
console.log("cause" in undefCause, "cause" in newUndef, "cause" in aggUndef, Reflect.has(newUndef, "cause"));
console.log("cause" in new TypeError("u", { cause: 1 }), "cause" in new TypeError("u"), "cause" in new TypeError("u", {}));
console.log("errors" in aggUndef, "message" in newUndef, "message" in new TypeError(), "stack" in newUndef);
// An inherited `cause` is found by HasProperty through the prototype chain.
const heir = Object.create(newUndef);
console.log("cause" in heir, Reflect.has(heir, "cause"), "cause" in Object.create(new TypeError("u")));
// Non-object options are ignored; a `cause` getter runs once, after HasProperty.
console.log("cause" in Error("m", 5 as any), "cause" in TypeError("m", "s" as any), "cause" in RangeError("m", null as any));
let getterRuns = 0;
const viaGetter = TypeError("g", { get cause() { getterRuns++; return "got"; } });
console.log(viaGetter.cause, getterRuns);
// AggregateError: message ToString, then InstallErrorCause, then IterableToList (20.5.7.1.1).
for (const make of [(e: any, m: any, o: any) => new AggregateError(e, m, o), (e: any, m: any, o: any) => AE(e, m, o)]) {
  const order: string[] = [];
  const errs = { [Symbol.iterator]() { order.push("iterate"); return [1][Symbol.iterator](); } };
  const msg = { toString() { order.push("message"); return "ordered"; } };
  const opts = new Proxy({ cause: 1 }, {
    has(t, k) { order.push("has " + String(k)); return Reflect.has(t, k); },
    get(t, k) { order.push("get " + String(k)); return Reflect.get(t, k); },
  });
  const agg = make(errs, msg, opts);
  console.log(order.join(","), agg.message, agg.cause, agg.errors);
}
