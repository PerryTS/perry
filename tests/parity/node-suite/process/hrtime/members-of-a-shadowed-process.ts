// A parameter or local named `process` is not node's, and an argument of
// hrtime.bigint or memoryUsage.rss is evaluated.
import { hrtime, memoryUsage } from "node:process";
import * as ns from "node:process";
const fake: any = {
  hrtime: { bigint: () => "own bigint" },
  memoryUsage: { rss: () => "own rss" },
};
function parameter(process: any) {
  console.log(process.hrtime.bigint(), (process.hrtime as any).bigint(), process.hrtime!.bigint(), (process.hrtime).bigint());
  console.log(process.memoryUsage.rss(), (process.memoryUsage as any).rss(), process.memoryUsage!.rss(), (process.memoryUsage).rss());
}
parameter(fake);
function local() {
  const process = fake;
  console.log(process.hrtime.bigint(), (process.hrtime as any).bigint(), process.hrtime!.bigint(), (process.hrtime).bigint());
  console.log(process.memoryUsage.rss(), (process.memoryUsage as any).rss(), process.memoryUsage!.rss(), (process.memoryUsage).rss());
}
local();

console.log(typeof process.hrtime.bigint(), typeof (process.hrtime as any).bigint(), typeof process.hrtime!.bigint(), typeof (process.hrtime).bigint());
console.log(typeof process.memoryUsage.rss(), typeof (process.memoryUsage as any).rss(), typeof process.memoryUsage!.rss(), typeof (process.memoryUsage).rss());

let n = 0;
const seen = (value: unknown) => [typeof value, n].join();
console.log(seen((process.hrtime as any).bigint(n++)), seen((process as any).hrtime.bigint(n++)));
// @ts-ignore
console.log(seen(process.hrtime.bigint(n++)), seen(process.memoryUsage.rss(n++)));
console.log(seen((hrtime as any).bigint(n++, n++)), seen((memoryUsage as any).rss(n++)), seen((ns.hrtime as any).bigint(n++)));
