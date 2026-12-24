// An error the top level throws goes to the 'uncaughtException' listeners; when
// one takes it, the rest of the module is skipped and the event loop runs.
// Each role runs in a child process of its own.
import { spawnSync } from "node:child_process";

const marker = "__uncaught_top_level_child__";
const at = process.argv.indexOf(marker);
const role = at < 0 ? "" : process.argv[at + 1];
const log = (...parts: unknown[]) => console.log(...parts);
const text = (e: any) => (e instanceof Error ? e.message : String(e));
const listen = () => process.on("uncaughtException", (e: any) => log("listener", text(e)));

const roles = [
  "listener", "event loop goes on", "in a function", "value", "undefined", "once", "two listeners",
  "exit in the listener", "exit code", "exit code set by the listener", "listener throws",
  "no listener", "removed", "caught", "finally", "timer throws later", "rejection first",
  "dead zone", "stack overflow", "computed name",
];

if (role) process.on("exit", (code) => log("exit", code));

if (role === "listener") { listen(); throw new Error("x"); }
if (role === "event loop goes on") {
  listen();
  setTimeout(() => log("timer"), 5);
  setImmediate(() => log("immediate"));
  Promise.resolve().then(() => log("microtask"));
  process.nextTick(() => log("tick"));
  log("before");
  throw new Error("x");
}
if (role === "in a function") {
  listen();
  const deep = (n: number): number => { if (n === 0) throw new Error("deep"); return deep(n - 1) + 1; };
  deep(50);
}
if (role === "value") { listen(); throw "text"; }
if (role === "undefined") { listen(); throw undefined; }
if (role === "once") {
  process.once("uncaughtException", (e: any) => log("once", text(e)));
  setTimeout(() => { throw new Error("second"); }, 1);
  throw new Error("first");
}
if (role === "two listeners") {
  listen();
  process.on("uncaughtException", (e: any) => log("second", text(e)));
  throw new Error("x");
}
if (role === "exit in the listener") {
  process.on("uncaughtException", () => { log("listener"); process.exit(3); });
  throw new Error("x");
}
if (role === "exit code") { listen(); process.exitCode = 5; throw new Error("x"); }
if (role === "exit code set by the listener") {
  process.on("uncaughtException", () => { process.exitCode = 6; });
  throw new Error("x");
}
if (role === "listener throws") {
  process.on("uncaughtException", () => { log("listener"); throw new Error("again"); });
  throw new Error("x");
}
if (role === "no listener") throw new Error("x");
if (role === "removed") {
  const listener = () => log("listener");
  process.on("uncaughtException", listener);
  process.off("uncaughtException", listener);
  throw new Error("x");
}
if (role === "caught") {
  listen();
  try { throw new Error("x"); } catch (e) { log("caught", text(e)); }
}
if (role === "finally") {
  listen();
  try { throw new Error("x"); } finally { log("finally"); }
}
if (role === "timer throws later") {
  listen();
  setTimeout(() => { throw new Error("later"); }, 1);
  throw new Error("x");
}
if (role === "rejection first") {
  listen();
  process.on("unhandledRejection", (e: any) => log("rejection", text(e)));
  Promise.reject(new Error("r"));
  throw new Error("x");
}
if (role === "dead zone") { listen(); log(late); }
if (role === "stack overflow") {
  process.on("uncaughtException", (e: any) => log("listener", e.name));
  const forever = (n: number): number => forever(n + 1) + 1;
  forever(0);
}
if (role === "computed name") {
  for (const name of ["uncaught", "warn"]) {
    process.on((name === "warn" ? "warning" : `${name}Exception`) as any, (e: any) => log("listener", text(e)));
  }
  throw new Error("x");
}
const late = 1;

if (role) {
  log("after", late);
} else {
  const script = process.argv[1];
  const self = typeof script === "string" && script.endsWith(".ts") ? [script] : [];
  for (const name of roles) {
    const child = spawnSync(process.execPath, [...self, marker, name], { encoding: "utf8" });
    console.log(`${name}: status=${child.status} reported=${child.stderr.includes("Error")}\n${child.stdout}`);
  }
}
