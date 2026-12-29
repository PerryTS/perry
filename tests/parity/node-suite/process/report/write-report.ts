import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const tempDir = mkdtempSync(join(tmpdir(), "perry-write-report-"));
const cwd = process.cwd();
process.on("exit", () => {
  process.chdir(cwd);
  rmSync(tempDir, { recursive: true, force: true });
});
// The file name goes to stderr as it was given, so it must not name the folder.
process.chdir(tempDir);
const target = "report.json";

try {
  rmSync(target);
} catch {
}

const written = process.report.writeReport(target);
const parsed = JSON.parse(readFileSync(target, "utf8"));

console.log("returned target:", written === target);
console.log("file exists:", existsSync(target));
console.log(
  "json core:",
  [
    parsed.header.event,
    parsed.header.trigger,
    typeof parsed.header.filename,
    typeof parsed.javascriptStack,
    Array.isArray(parsed.nativeStack),
    typeof parsed.resourceUsage.fsActivity,
  ].join(","),
);

rmSync(target);
