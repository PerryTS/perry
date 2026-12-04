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
