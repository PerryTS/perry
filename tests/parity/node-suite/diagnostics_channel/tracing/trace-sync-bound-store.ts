import { tracingChannel, channel } from "node:diagnostics_channel";
import { AsyncLocalStorage } from "node:async_hooks";

// traceSync runs the stores bound to its `start` channel around the start
// publish, the traced call and the end / error publishes (Node:
// `start.runStores(context, ...)`).
const als = new AsyncLocalStorage<any>();
const tc = tracingChannel("dc-trace-sync-bound-store");
const seen: string[] = [];
tc.subscribe({
  start: (ctx: any) => seen.push(`start:${als.getStore()?.tag}`),
  end: (ctx: any) => seen.push(`end:${als.getStore()?.tag}:${ctx.result ?? ctx.error?.message}`),
  error: (ctx: any) => seen.push(`error:${als.getStore()?.tag}`),
});
(tc.start as any).bindStore(als, (ctx: any) => ({ tag: `T${ctx.id}` }));

function fn(this: any, a: number, b: number) {
  seen.push(`fn:${als.getStore()?.tag}:${this.k}:${a + b}`);
  return a + b;
}
console.log("result:", tc.traceSync(fn, { id: 1 }, { k: "this" }, 2, 3));
try {
  tc.traceSync(() => {
    seen.push(`throw:${als.getStore()?.tag}`);
    throw new Error("boom");
  }, { id: 2 });
} catch (e: any) {
  console.log("caught:", e.message);
}
console.log("outside:", als.getStore());
console.log(seen.join("\n"));

// A store bound without a transform gets the context itself.
const als2 = new AsyncLocalStorage<any>();
const tc2 = tracingChannel("dc-trace-sync-bound-store-2");
channel("tracing:dc-trace-sync-bound-store-2:start").bindStore(als2);
console.log("plain:", tc2.traceSync(() => als2.getStore().id, { id: 7 }));
