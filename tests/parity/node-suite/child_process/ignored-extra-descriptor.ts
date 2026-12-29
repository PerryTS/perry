// An "ignore" slot from 3 on is closed in the child, also when this process
// was itself started with a descriptor under that number.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const script = "if [ -e /dev/fd/3 ]; then echo open; cat <&3; else echo closed; fi";
if (process.env.INHERITED_FILE) {
  const sync = spawnSync("/bin/sh", ["-c", script], { stdio: ["ignore", "pipe", "inherit", "ignore"], encoding: "utf8" });
  console.log("spawnSync", sync.status, JSON.stringify(sync.stdout));
  const child = spawn("/bin/sh", ["-c", script], { stdio: ["ignore", "pipe", "inherit", "ignore"] });
  let out = "";
  child.stdout!.on("data", (chunk) => (out += chunk));
  child.on("close", (code) => console.log("spawn", code, JSON.stringify(out)));
} else {
  const dir = mkdtempSync(join(tmpdir(), "perry-ignored-fd-"));
  const file = join(dir, "inherited");
  writeFileSync(file, "descriptor of the parent\n");
  const self = /node(\.exe)?$/.test(process.execPath) ? [...process.execArgv, process.argv[1]] : [];
  const run = spawnSync("/bin/sh", ["-c", 'exec "$@" 3<"$INHERITED_FILE"', "sh", process.execPath, ...self], {
    env: { ...process.env, INHERITED_FILE: file },
    encoding: "utf8",
    timeout: 5000,
  });
  console.log(run.status, run.stdout, run.stderr);
  rmSync(dir, { recursive: true, force: true });
}
