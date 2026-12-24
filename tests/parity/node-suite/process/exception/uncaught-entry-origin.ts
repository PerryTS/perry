// The origin of an error the ES module entry throws, directly or after a
// top-level await. A capture callback changes the origin the monitor gets; an
// auxiliary callback does not. Each role runs in a child process of its own.
import { spawnSync } from "node:child_process";

const marker = "__uncaught_entry_origin_child__";
const at = process.argv.indexOf(marker);
const role = at < 0 ? "" : process.argv[at + 1];
const p: any = process;

if (role) {
  p.on("uncaughtExceptionMonitor", (e: any, origin: any) => console.log("monitor", e.message, origin));
  p.on("unhandledRejection", () => console.log("not a rejection of the program"));
}
if (role.includes("listener")) {
  p.on("uncaughtException", (e: any, origin: any) => console.log("listener", e.message, origin));
}
if (role.includes("capture")) {
  p.setUncaughtExceptionCaptureCallback((...args: any[]) => console.log("capture", args.length, args[0].message));
}
if (role.includes("auxiliary")) {
  p.addUncaughtExceptionCaptureCallback((e: any) => console.log("auxiliary", e.message));
}
if (role.startsWith("await")) await null;
if (role) throw new Error("entry");

const script = process.argv[1];
const self = typeof script === "string" && script.endsWith(".ts") ? [script] : [];
for (const when of ["direct", "await"]) {
  for (const taker of ["nobody", "listener", "capture", "auxiliary listener"]) {
    const name = `${when} ${taker}`;
    const child = spawnSync(process.execPath, [...self, marker, name], { encoding: "utf8" });
    console.log(`${name}: status=${child.status} reported=${child.stderr.includes("Error: entry")}\n${child.stdout}`);
  }
}
