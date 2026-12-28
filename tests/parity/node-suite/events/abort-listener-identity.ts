// Listener identity (callback + capture) with AbortSignal.any() and
// the `signal` option included.
const log: string[] = [];
const say = (name: string) => () => log.push(name);
const flush = (label: string) => console.log(label, log.splice(0).join(","));

const target = new EventTarget();
const a = say("a");
const handler = { handleEvent: () => log.push("handle") };
target.addEventListener("x", a);
target.addEventListener("x", a, false);
target.addEventListener("x", a, { once: true });
target.addEventListener("x", a, true);
target.addEventListener("x", handler);
target.addEventListener("x", handler);
target.dispatchEvent(new Event("x"));
flush("duplicates");
target.removeEventListener("x", a);
target.addEventListener("x", a);
target.dispatchEvent(new Event("x"));
flush("re-add");
const o = say("once");
target.addEventListener("y", o, { once: true });
target.dispatchEvent(new Event("y"));
target.dispatchEvent(new Event("y"));
target.addEventListener("y", o);
target.dispatchEvent(new Event("y"));
flush("once");

const { port1, port2 } = new MessageChannel();
const mixed = say("mixed");
(port1 as any).on("z", mixed);
port1.addEventListener("z", mixed);
port1.addEventListener("z", say("web"));
port1.dispatchEvent(new Event("z"));
flush("node and web");
(port1 as any).off("z", mixed);
port1.dispatchEvent(new Event("z"));
flush("off");
port1.close();
port2.close();

const one = new AbortController();
const two = new AbortController();
one.signal.addEventListener("abort", say("source-before"));
const any = AbortSignal.any([one.signal, two.signal, one.signal]);
const nested = AbortSignal.any([any, two.signal]);
const later = AbortSignal.any([one.signal]);
nested.addEventListener("abort", say("nested"));
any.addEventListener("abort", say("any"));
later.addEventListener("abort", say("later"));
one.signal.addEventListener("abort", say("source-after"));
const guarded = new EventTarget();
const g = say("guarded");
guarded.addEventListener("x", g, { signal: one.signal });
guarded.addEventListener("x", say("kept"), { signal: two.signal });
one.abort("first");
// Sorted: this case checks who fires, not the order across any() chains.
console.log("aborted", log.splice(0).sort().join(","));
console.log(any.reason, nested.reason, later.reason, two.signal.aborted);
guarded.dispatchEvent(new Event("x"));
flush("signal option");
const pre = AbortSignal.any([two.signal, AbortSignal.abort("pre"), one.signal]);
console.log(pre.aborted, pre.reason);
two.abort("second");
console.log(any.reason, nested.reason);
flush("second");
