// parity-node-argv: --expose-gc
// The AsyncLocalStorage store a cleanup callback sees.
import { AsyncLocalStorage } from "node:async_hooks";
declare function gc(): void;
const als = new AsyncLocalStorage<string>();
const log: string[] = [];
const reg = als.run("ctor", () => new FinalizationRegistry<string>((h) => {
  log.push(String(als.getStore()));
}));
als.run("register", () => {
  for (let i = 0; i < 2; i++) reg.register({ i: i }, "h" + i);
});
als.run("gc", () => gc());
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
als.run("main", async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  console.log(log.join(","));
});
