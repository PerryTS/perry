// child.kill() and process.kill(): signal 0, names, numbers and bad signals.
import { exec, execFile, spawn, spawnSync } from "node:child_process";
const attempt = (f: () => unknown) => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.syscall} ${e.message}`;
  }
};
const sleep = () => spawn("/bin/sh", ["-c", "exec sleep 5"]);
const closed = (child: any) => new Promise<string>((resolve) => child.on("close", (code: any, signal: any) => resolve(`${code} ${signal}`)));

// Signal 0 asks whether the child is there and ends nothing.
for (const [name, start] of [
  ["spawn", sleep],
  ["exec", () => exec("exec sleep 5", () => {})],
  ["execFile", () => execFile("/bin/sh", ["-c", "exec sleep 5"], () => {})],
] as [string, () => any][]) {
  const child = start();
  const end = closed(child);
  console.log(name, child.killed, child.kill(0), child.killed, child.kill(0), process.kill(child.pid, 0));
  await new Promise((resolve) => setTimeout(resolve, 100));
  console.log(name, "still there", child.exitCode, child.signalCode, child.kill(0));
  console.log(name, child.kill("SIGINT"), child.killed, await end);
  console.log(name, "after the end", child.kill(0), child.kill(), child.kill("SIGKILL"), child.killed);
}

// What ends the child.
for (const args of [[], [undefined], [null], [""], [NaN], [false], ["SIGTERM"], ["SIGKILL"], ["sigint"], ["SigHup"], [15], [9], [1], ["SIGUSR1"], ["SIGXCPU"], ["SIGSYS"], ["SIGIOT"]] as any[][]) {
  const child = sleep();
  const end = closed(child);
  const result = attempt(() => (child as any).kill(...args));
  const { killed } = child;
  if (!killed) child.kill("SIGHUP");
  console.log("kill", args, result, killed, await end);
}

// What does not.
const child = sleep();
const end = closed(child);
for (const signal of ["SIGFOO", "TERM", "0", "15", "constructor", 1000, -1, 1.5, 32.5, Infinity, true, {}, [], 0n, Symbol("s")] as any[]) {
  console.log("kill", typeof signal, attempt(() => child.kill(signal)), child.killed);
}
console.log("minus zero", child.kill(-0), child.killed);
for (const signal of ["SIGFOO", "TERM", "0", "15", "sigterm", 1000, -1, 1.5, Infinity, true, {}, "constructor"] as any[]) {
  console.log("process.kill", typeof signal, attempt(() => process.kill(child.pid!, signal)));
}
for (const signal of [0, -0] as any[]) {
  console.log("process.kill", JSON.stringify(signal), attempt(() => process.kill(child.pid!, signal)));
}
await new Promise((resolve) => setTimeout(resolve, 100));
console.log("still there", child.exitCode, child.signalCode, child.killed);
console.log(process.kill(child.pid!, "SIGTERM"), child.killed, await end);
console.log("gone", attempt(() => process.kill(child.pid!, 0)), attempt(() => process.kill(child.pid!)));
console.log(attempt(() => process.kill(process.pid, 0)));
for (const args of [[], [0], [undefined], [null], [NaN], [""], [false], ["SIGINT"], ["SIGXCPU"]] as any[][]) {
  const child = sleep();
  const end = closed(child);
  console.log("process.kill", args, (process.kill as any)(child.pid!, ...args));
  if (args[0] === 0) child.kill("SIGHUP");
  console.log(await end);
}
const other: any = spawn("./no such program");
other.on("error", () => {});
console.log("not started", other.kill(0), other.kill(), other.killed, attempt(() => other.kill("SIGFOO")));
const owner = sleep();
const { kill } = owner;
const detached = sleep();
const detachedEnd = closed(detached);
console.log("call", (kill as any).call(detached, 0), (kill as any).apply(detached), await detachedEnd, owner.killed);
owner.kill();

// killSignal takes the same names, and no 0.
for (const killSignal of ["SIGKILL", "sigint", "SIGXCPU", 9, null, undefined, 0, "SIGFOO", "9", 1000, true, {}] as any[]) {
  console.log("killSignal", typeof killSignal, attempt(() => spawnSync("/bin/sh", ["-c", "exec sleep 5"], { timeout: 50, killSignal }).signal));
}
