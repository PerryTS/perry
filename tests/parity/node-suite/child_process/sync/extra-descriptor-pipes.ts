// A pipe in slot 3 or later of a synchronous call is read into `output`, and
// counts for `maxBuffer`.
import { execFileSync, spawnSync } from "node:child_process";
import { closeSync, mkdtempSync, openSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "perry-sync-descriptors-"));
writeFileSync(join(dir, "five"), "five\n");
const five = openSync(join(dir, "five"), "r");
const script = "const fs=require('fs');fs.writeSync(3,'three');process.stdout.write(fs.readFileSync(5))";
const stdio: any[] = ["ignore", "pipe", "pipe", "pipe", "ignore", five];

const text = spawnSync("node", ["-e", script], { stdio, encoding: "utf8" });
console.log("text", text.status, JSON.stringify(text.output));
const bytes = spawnSync("node", ["-e", "require('fs').writeSync(3,'abc')"], { stdio: stdio.slice(0, 4) });
console.log("bytes", bytes.status, bytes.output.map((slot) => slot && Buffer.isBuffer(slot) && slot.toString("hex")));

const endless = "const fs=require('fs');fs.writeSync(3,'x'.repeat(5000));setInterval(()=>{},1000)";
const full = spawnSync("node", ["-e", endless], { stdio: stdio.slice(0, 4), maxBuffer: 1000 });
console.log("maxBuffer", full.status, full.signal, (full.error as any)?.code);
const signal = spawnSync("node", ["-e", endless], { stdio: stdio.slice(0, 4), maxBuffer: 1000, killSignal: "SIGKILL" });
console.log("killSignal", signal.status, signal.signal);

try {
  execFileSync("node", ["-e", "require('fs').writeSync(3,'why');process.exit(4)"], { stdio: stdio.slice(0, 4) });
} catch (error: any) {
  console.log("execFileSync", error.status, error.output.length, String(error.output[3]));
}
const bad = spawnSync("node", ["-e", "0"], { stdio: ["ignore", "pipe", "pipe", 987_654] });
console.log("closed descriptor", bad.status, (bad.error as any)?.code, (bad.error as any)?.errno < 0);
closeSync(five);
rmSync(dir, { recursive: true, force: true });
