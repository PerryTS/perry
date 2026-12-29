// Node's own process as a parameter or local named `process`, and as the
// argument of a CommonJS-style wrapper.
const read = (process: any) => [
  typeof process.hrtime.bigint(), typeof (process.hrtime as any).bigint(), typeof process.hrtime!.bigint(), typeof process.hrtime["bigint"](),
  typeof process.memoryUsage.rss(), typeof (process.memoryUsage as any).rss(), typeof process.memoryUsage!.rss(), typeof process.memoryUsage?.rss(),
].join();
console.log("parameter", read(process), read(globalThis.process));
function local() {
  const process = globalThis.process;
  return [typeof process.hrtime.bigint(), typeof process.memoryUsage.rss(), process.memoryUsage.rss() > 0].join();
}
console.log("local", local());
const mod = { exports: {} as any };
(function (this: any, exports: any, module: any, process: any) {
  exports.time = () => typeof process.hrtime.bigint();
  module.exports.rss = () => typeof process.memoryUsage.rss();
}).call(mod.exports, mod.exports, mod, process);
console.log("wrapper", mod.exports.time(), mod.exports.rss());
let calls = 0;
const counted = (process: any) => [typeof process.hrtime.bigint(calls++), typeof process.memoryUsage.rss(calls++), calls].join();
console.log("arguments", counted(process));
