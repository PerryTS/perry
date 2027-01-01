// parity-gc: stress
// A resolve hook takes its own registration away: its load hook is held by
// nobody afterwards and does not run.
import { registerHooks } from "node:module";
const long = (c: string, i: number) => c.repeat(40) + i;
let kept: string[] = [];
let hooks: { deregister(): void } | undefined;
const install = (tag: string) =>
  registerHooks({
    resolve(specifier: string, context: any, next: any) {
      hooks?.deregister();
      hooks = undefined;
      kept = [];
      for (let i = 0; i < 64; i++) kept.push(long("z", i));
      console.log("resolve", specifier, kept.length);
      return next(specifier, context);
    },
    load(url: string, context: any, next: any) {
      console.log("load", tag);
      return next(url, context);
    },
  });
hooks = install(long("t", 1));
const path = true ? "./fixtures/loader-hook-first.ts" : "./fixtures/loader-hook-second.ts";
const first = await import(path);
console.log(first.value);
