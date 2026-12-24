// %Error%'s statics are inherited by each native error constructor
// (20.5.6.1: its [[Prototype]] is %Error%). The first thing the program asks
// of each constructor is one of them, read in a different form, so nothing
// else has built the constructor before.
const has = (v: any): string => typeof v;
const key = (s: string): string => s.split("").join("");
const T: any = TypeError;
console.log("type", has(T.isError), has(T.absentMember));
console.log("range", has((RangeError as any).isError), (RangeError as any).stackTraceLimit);
console.log("syntax", has((SyntaxError as any)[key("isError")]));
console.log("reference", has((globalThis as any).ReferenceError.captureStackTrace));
const { isError: fromEval } = EvalError as any;
console.log("eval", has(fromEval));
console.log("uri", (URIError as any).isError(new URIError("u")), (URIError as any).isError({}));
console.log("aggregate", has((AggregateError as any)?.isError));
console.log("suppressed", (globalThis as any).SuppressedError.stackTraceLimit);
const E: any = Error;
for (const C of [TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError, AggregateError] as any[]) {
  console.log(C.name, C.isError === E.isError, C.captureStackTrace === E.captureStackTrace,
    Object.getPrototypeOf(C) === Error, Object.prototype.hasOwnProperty.call(C, "isError"), "isError" in C,
    Object.getOwnPropertyNames(C).join(), C.length, has(C.call), C.absentMember);
}
class Mine extends TypeError {}
console.log((Mine as any).isError === E.isError, new Mine("m") instanceof TypeError, (Mine as any).stackTraceLimit);
// Inherited reads are live; a write makes an own property.
E.stackTraceLimit = 7;
console.log((RangeError as any).stackTraceLimit, (Mine as any).stackTraceLimit);
(RangeError as any).stackTraceLimit = 3;
console.log((RangeError as any).stackTraceLimit, E.stackTraceLimit, (TypeError as any).stackTraceLimit);
const target: any = {};
(TypeError as any).captureStackTrace(target);
console.log(has(target.stack));
