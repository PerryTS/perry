import { tracingChannel } from "node:diagnostics_channel";

// traceSync / tracePromise call fn with thisArg and every argument after it
// (Node: ReflectApply(fn, thisArg, args)), with and without subscribers.
const thisArg = { label: "this" };
function fn(this: any, a: any, b: any, c: any, ...more: any[]) {
  return `${this === thisArg}:${a}:${b}:${c}:${more.length}`;
}

const idle = tracingChannel("dc-trace-rest-args-idle");
const idleCtx: any = {};
console.log("idle sync:", idle.traceSync(fn, idleCtx, thisArg, 1, "two", 3, 4, 5));
const idlePromise = idle.tracePromise(async function (this: any, a: any, b: any) {
  return `${this === thisArg}:${a}:${b}`;
}, idleCtx, thisArg, "x", "y");
console.log("idle context keys:", Object.keys(idleCtx).join(",") || "(none)");

const live = tracingChannel("dc-trace-rest-args-live");
const events: string[] = [];
live.subscribe({
  start: (ctx: any) => events.push(`start:${ctx.id}`),
  end: (ctx: any) => events.push(`end:${ctx.result}`),
  asyncStart: (ctx: any) => events.push(`asyncStart:${ctx.result}`),
  asyncEnd: () => events.push("asyncEnd"),
  error: () => events.push("error"),
});
console.log("live sync:", live.traceSync(fn, { id: "s" }, thisArg, "a", "b", "c"));
const livePromise = live.tracePromise(async function (this: any, a: any, b: any) {
  return `${this === thisArg}:${a}:${b}`;
}, { id: "p" }, thisArg, "p1", "p2");

Promise.all([idlePromise, livePromise]).then(([i, l]) => {
  console.log("idle promise:", i);
  console.log("live promise:", l);
  console.log("events:", events.join("|"));
});
