// console.time/timeLog/timeEnd coerce an object label twice (the trace-event
// name, then the timer key); count/countReset coerce it once.
const seen: string[] = [];
const label = {
  toString() {
    seen.push("toString");
    return "L";
  },
};
const elapsed = /\d+(\.\d+)?m?s$/;
const write = process.stdout.write.bind(process.stdout);
(process.stdout as any).write = (chunk: string) =>
  write(String(chunk).replace(elapsed, "<elapsed>"));

console.time(label as any);
console.log("time:", seen.splice(0).length);
console.timeLog(label as any, "extra");
console.log("timeLog:", seen.splice(0).length);
console.timeEnd(label as any);
console.log("timeEnd:", seen.splice(0).length);
console.count(label as any);
console.log("count:", seen.splice(0).length);
console.countReset(label as any);
console.log("countReset:", seen.splice(0).length);
console.time("plain");
console.timeEnd("plain");
