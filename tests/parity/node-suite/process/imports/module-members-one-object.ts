// Every form that names node:process reads the members of the one process
// object: the global, a namespace import, named imports and the default import.
import * as ns from "node:process";
import processDefault, { argv, argv0, env, execArgv, execPath, pid, ppid, title, umask, availableMemory } from "node:process";

const named: Record<string, unknown> = {
  argv, argv0, env, execArgv, execPath, pid, ppid, title, umask, availableMemory,
};
for (const [key, value] of Object.entries(named)) {
  const global = (process as any)[key];
  console.log(key, typeof value, typeof global === typeof value);
}
console.log("argv", ns.argv === process.argv, argv === process.argv, ns.argv.length === argv.length);
console.log("title", ns.title === process.title, title === process.title);
console.log("ids", ns.pid === process.pid, ns.ppid === process.ppid, ns.arch === process.arch, ns.platform === process.platform);
console.log("paths", ns.execPath === process.execPath, ns.argv0 === process.argv0, ns.execArgv.length === process.execArgv.length);
console.log("env", ns.env === process.env);
console.log("functions", ns.umask === process.umask, umask === process.umask, availableMemory === process.availableMemory);
console.log("default", ns.default === process, processDefault === process, (process as any).default);
for (const key of ["availableMemory", "constrainedMemory", "emitWarning", "exit", "threadCpuUsage", "umask"]) {
  console.log(key, Object.hasOwn(process, key), Object.keys(process).includes(key), typeof (process as any)[key]);
}
