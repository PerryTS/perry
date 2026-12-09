import { spawn, spawnSync, execFileSync } from "node:child_process";

const prog = "process.stdout.write('out'); process.stderr.write('err'); process.exit(3)";

const text = spawnSync("node", ["-e", prog], { encoding: "utf8" });
console.log("text status:", text.status, "signal:", text.signal);
console.log("text stdout:", typeof text.stdout, JSON.stringify(text.stdout));
console.log("text stderr:", typeof text.stderr, JSON.stringify(text.stderr));
console.log("text pid:", typeof text.pid);

const raw = spawnSync("node", ["-e", prog]);
console.log("raw status:", raw.status, "signal:", raw.signal);
console.log("raw stdout:", Buffer.isBuffer(raw.stdout), String(raw.stdout));
console.log("raw stderr:", Buffer.isBuffer(raw.stderr), String(raw.stderr));
console.log("raw pid:", typeof raw.pid);

const ok = execFileSync("node", ["-e", "process.stdout.write('hello')"], { encoding: "utf8" });
console.log("execFileSync:", JSON.stringify(ok));
console.log("execFileSync buffer:", Buffer.isBuffer(execFileSync("node", ["-e", "process.stdout.write('b')"])));

const child = spawn("node", ["-e", "process.exit(2)"]);
child.on("close", (code: number | null, signal: string | null) => {
  console.log("close:", code, signal);
});
