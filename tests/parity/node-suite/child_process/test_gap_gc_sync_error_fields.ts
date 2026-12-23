// execSync/execFileSync throw an error carrying status, signal, output, pid,
// stdout and stderr (plus code/errno/syscall for a timeout), and spawnSync's
// result carries an error on a spawn failure or timeout. Building the output
// array and each string field allocates: with large outputs and collections
// between runs, every field must come back whole and in Node's key order.
import { execFileSync, execSync, spawnSync } from "node:child_process";

const N = 20000;
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 20000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}
const sh = (a: string, b: string, rc: number) =>
  `head -c ${N} /dev/zero | tr '\\0' ${a}; head -c ${N} /dev/zero | tr '\\0' ${b} >&2; exit ${rc}`;
const whole = (s: any, c: string) => {
  const t = typeof s === "string" ? s : Buffer.isBuffer(s) ? s.toString("latin1") : "";
  return t.length === N && t[0] === c && t[N >> 1] === c && t[N - 1] === c;
};
function describe(e: any, a: string, b: string): string {
  return [
    Object.keys(e).join(","),
    "status=" + e.status,
    "signal=" + JSON.stringify(e.signal),
    "code=" + JSON.stringify(e.code),
    "syscall=" + JSON.stringify(e.syscall),
    "pid=" + typeof e.pid,
    "stdout=" + whole(e.stdout, a),
    "stderr=" + whole(e.stderr, b),
    "output=" + (Array.isArray(e.output) && e.output[0] === null && whole(e.output[1], a) && whole(e.output[2], b)),
  ].join(" ");
}

const seen = new Map<string, number>();
function note(line: string): void {
  seen.set(line, (seen.get(line) || 0) + 1);
}
for (let i = 0; i < 8; i++) {
  churn();
  try {
    execFileSync("/bin/sh", ["-c", sh("a", "b", 3)], { encoding: "utf8", stdio: "pipe" });
    note("execFileSync no throw");
  } catch (e: any) {
    note("execFileSync " + describe(e, "a", "b"));
  }
  churn();
  try {
    execSync(sh("c", "d", 4), { stdio: "pipe" });
    note("execSync no throw");
  } catch (e: any) {
    note("execSync " + describe(e, "c", "d"));
  }
  churn();
  try {
    execFileSync("/bin/sh", ["-c", "kill -TERM $$"], { encoding: "utf8", stdio: "pipe" });
    note("signal no throw");
  } catch (e: any) {
    note("signal " + Object.keys(e).join(",") + " status=" + e.status + " signal=" + e.signal);
  }
  churn();
  try {
    execFileSync("/bin/sleep", ["5"], { timeout: 50, encoding: "utf8", stdio: "pipe" });
    note("timeout no throw");
  } catch (e: any) {
    // The timeout and spawn-failure key sets differ from Node for reasons
    // other than rooting: only the made values are shown.
    note("timeout code=" + e.code + " signal=" + e.signal + " status=" + e.status + " output=" + Array.isArray(e.output));
  }
  churn();
  const r: any = spawnSync("/nonexistent/cproot-y", ["z"]);
  note("spawnSync enoent code=" + r.error.code + " syscall=" + r.error.syscall + " path=" + r.error.path);
  churn();
  const t: any = spawnSync("/bin/sleep", ["5"], { timeout: 50 });
  note("spawnSync timeout code=" + t.error.code + " syscall=" + t.error.syscall + " signal=" + t.signal);
}
for (const [line, n] of seen) console.log(n, line);
