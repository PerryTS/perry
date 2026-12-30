// A read of process.env.X must answer the last write, however often the same
// name was read before it and by whichever road the write came.
import { execFileSync } from "node:child_process";

const env = process.env;
// A plain `process.env.X = "text"` at the top of a module is applied before its
// body runs, so the writes name their key at run time.
const key = (name: string) => name.split("").join("");
const read = () => [
  process.env.RAW_A,
  env.RAW_A,
  env["RAW_" + "A"],
  "RAW_A" in process.env,
  Object.keys(env).includes("RAW_A"),
  { ...env }.RAW_A,
];
const show = (name: string) => console.log(name, JSON.stringify(read()), JSON.stringify(read()));

show("unset");
process.env[key("RAW_A")] = "one";
show("assigned");
(process.env as any)[key("RAW_A")] = 2;
show("number");
process.env[key("RAW_A")] = "";
show("empty");
delete process.env.RAW_A;
show("deleted");
Object.assign(process.env, { RAW_A: "three" });
show("Object.assign");
Reflect.set(env, "RAW_A", "four");
show("Reflect.set");
Reflect.deleteProperty(env, "RAW_A");
show("Reflect.deleteProperty");
process.env[key("RAW_A")] = "é😀";
show("wide");

for (let i = 0; i < 300; i++) {
  process.env[key("RAW_A")] = `v${i}`;
  if (process.env.RAW_A !== `v${i}`) throw new Error(`stale ${i}`);
  if (i % 3 === 0) delete process.env.RAW_A;
  if ((process.env.RAW_A === undefined) !== (i % 3 === 0)) throw new Error(`kept ${i}`);
}
console.log("loop", process.env.RAW_A);

// More names than any small table holds.
for (let i = 0; i < 200; i++) process.env[`RAW_N${i}`] = `n${i}`;
let wrong = 0;
for (let k = 0; k < 3; k++) {
  for (let i = 0; i < 200; i++) if (process.env[`RAW_N${i}`] !== `n${i}`) wrong++;
}
console.log("names", wrong, process.env.RAW_N7, process.env.RAW_N77);

// What a program builds from the string must not change the string.
process.env[key("RAW_S")] = "outer";
let a = process.env.RAW_S;
const b = a;
a += "!";
for (let i = 0; i < 50; i++) a += i;
console.log("append", a.length, b, process.env.RAW_S, process.env.RAW_S === b);
const kept: string[] = [];
for (let i = 0; i < 200000; i++) {
  const s = process.env.RAW_S + i;
  if (i % 50000 === 0) kept.push(s);
}
console.log("collect", kept.join(), process.env.RAW_S);

process.env[key("RAW_A")] = "parent";
if (process.platform !== "win32") {
  const sh = (options = {}) =>
    execFileSync("/bin/sh", ["-c", 'echo "$RAW_A|$RAW_S|$RAW_B"'], options).toString().trim();
  console.log("child", process.env.RAW_A, sh(), sh({ env: { RAW_B: "only" } }));
  delete process.env.RAW_S;
  console.log("child", process.env.RAW_S, sh());
}
