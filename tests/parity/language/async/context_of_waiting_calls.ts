// AsyncLocalStorage, async hooks and unhandled rejections around an await
// whose promise takes the direct road before and after they come into use.
import { AsyncLocalStorage, createHook, executionAsyncId } from "node:async_hooks";
const log: string[] = [];
const als = new AsyncLocalStorage<string>();
const open: ((v?: any) => void)[] = [];
const gate = () => new Promise<any>((r) => open.push(r));

const plain = (async () => {
  await gate();
  log.push("plain " + als.getStore());
  await null;
  log.push("plain2 " + als.getStore());
})();
const inside = als.run("A", async () => {
  await null;
  log.push("in " + als.getStore());
  await gate();
  log.push("in2 " + als.getStore());
  als.enterWith("B");
  await gate();
  log.push("in3 " + als.getStore());
  await Promise.all([null, (async () => { await null; log.push("child " + als.getStore()); })()]);
});
await new Promise((r) => setTimeout(r, 0));
// The store follows the code that waits, not the code that settles.
als.run("settler", () => open.splice(0).forEach((f) => f()));
await new Promise((r) => setTimeout(r, 0));
als.run("settler", () => open.splice(0).forEach((f) => f()));
await Promise.all([plain, inside]);
log.push("outside " + als.getStore());

// A hook that comes into use while a call waits sees its later resumptions.
const waiting = (async () => {
  await gate();
  await null;
  await null;
  return executionAsyncId() > 0;
})();
await null;
let init = 0, before = 0, after = 0, resolved = 0;
const hook = createHook({
  init(_id, type) { if (type === "PROMISE") init++; },
  before() { before++; }, after() { after++; }, promiseResolve() { resolved++; },
}).enable();
open.splice(0).forEach((f) => f());
log.push("id " + (await waiting));
hook.disable();
log.push([init > 0, before > 0, after > 0, resolved > 0].join());

const rejections: string[] = [];
process.on("unhandledRejection", (e: any) => rejections.push("unhandled " + (e?.message ?? e)));
process.on("rejectionHandled", () => rejections.push("handled late"));
const lost = async (m: string, p: any) => { await p; throw new Error(m); };
lost("one", null);
lost("two", new Promise((r) => setTimeout(r, 0)));
const kept = lost("three", null);
(async () => { await Promise.reject("four"); })();
await lost("caught", null).catch((e) => log.push(e.message));
const all = Promise.all([lost("five", null), lost("six", null)]);
await new Promise((r) => setTimeout(r, 5));
kept.catch(() => {});
all.catch(() => {});
await new Promise((r) => setTimeout(r, 5));
console.log(log.concat(rejections).join("\n"));
