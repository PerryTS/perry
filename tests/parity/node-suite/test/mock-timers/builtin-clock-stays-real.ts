// The mock replaces the Date of the program. The built-in modules read the
// clock of the system.
import { mock } from "node:test";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import * as v8 from "node:v8";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "perry-mock-clock-"));
const file = path.join(root, "file");
fs.writeFileSync(file, "text");
mock.timers.enable({ apis: ["Date"], now: 1000 });
console.log(Date.now(), new Date().getTime(), Date().includes("1970"));
fs.utimesSync(file, -1, -1);
console.log("fs.utimes, negative time:", fs.statSync(file).mtimeMs > 1e12);
const year = new Intl.DateTimeFormat("en", { year: "numeric", timeZone: "UTC" });
console.log("Intl.DateTimeFormat:", year.format() !== "1970", year.formatToParts()[0].value !== "1970");
console.log("of a mocked Date:", year.format(new Date()));
const profiler = new v8.GCProfiler();
profiler.start();
console.log("v8.GCProfiler:", (profiler.stop() as any).startTime > 1e12);
mock.timers.reset();
fs.rmSync(root, { recursive: true });
