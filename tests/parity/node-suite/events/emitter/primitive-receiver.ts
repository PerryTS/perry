// A method of EventEmitter on a value that is no object. The bits of the small
// numbers look like heap addresses.
import { EventEmitter } from "node:events";
const m = 5e-324;
const receivers: [string, any][] = [["min", m], ["21", m * 2 ** 21], ["28", m * 2 ** 28], ["33", m * 2 ** 33], ["40", m * 2 ** 40], ["1.5", 1.5], ["7", 7], ["string", "text"], ["true", true], ["false", false], ["null", null], ["undefined", undefined], ["bigint", 1n], ["symbol", Symbol("s")]];
const f = () => {};
const calls: [string, any[]][] = [["on", ["x", f]], ["addListener", ["x", f]], ["once", ["x", f]], ["prependListener", ["x", f]], ["prependOnceListener", ["x", f]], ["emit", ["x"]], ["emit", ["error", new Error("unheard")]], ["removeListener", ["x", f]], ["off", ["x", f]], ["removeAllListeners", ["x"]], ["removeAllListeners", []], ["listenerCount", ["x"]], ["listeners", ["x"]], ["rawListeners", ["x"]], ["eventNames", []], ["getMaxListeners", []]];
for (const [name, args] of calls) for (const [label, value] of receivers) {
  // Node's own internals word this one: "Reflect.ownKeys called on non-object".
  if (name === "eventNames" && value != null) continue;
  let result;
  try { const r = (EventEmitter.prototype as any)[name].call(value, ...args); result = Array.isArray(r) ? "array " + r.length : Object(r) === r ? "object" : typeof r + " " + String(r); }
  catch (e: any) { result = e.name + ": " + e.message; }
  console.log(name, args.length, label, "|", result);
}
