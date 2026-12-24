// A finished exec/execFile builds its callback arguments (stdout, stderr, then
// the error) and fires the callback after other children's exit/close
// listeners ran. Each output and each error string allocates; with large
// outputs and listeners that churn, collections move the outputs, the error
// fields and the callback while they wait. Every value must come back whole.
import { exec, execFile } from "node:child_process";

const N = 20000;
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 20000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}
const sh = (a: string, b: string, rc: number) =>
  `head -c ${N} /dev/zero | tr '\\0' ${a}; head -c ${N} /dev/zero | tr '\\0' ${b} >&2; exit ${rc}`;
const whole = (s: any, c: string) =>
  typeof s === "string" && s.length === N && s[0] === c && s[N >> 1] === c && s[N - 1] === c;
function describe(err: any): string {
  if (err === null) return "null";
  return [
    err.constructor.name,
    Object.keys(err).join(","),
    "code=" + JSON.stringify(err.code),
    "killed=" + err.killed,
    "signal=" + JSON.stringify(err.signal),
    "cmd=" + JSON.stringify(typeof err.cmd === "string" ? err.cmd.slice(0, 20) : err.cmd),
  ].join(" ");
}

const lines: string[] = [];
let pending = 0;
function done(line: string): void {
  lines.push(line);
  churn();
  if (--pending === 0) {
    lines.sort();
    for (const l of lines) console.log(l);
  }
}

const ROUNDS = 6;
for (let i = 0; i < ROUNDS; i++) {
  const rc = i % 3;
  pending++;
  const child = execFile("/bin/sh", ["-c", sh("a", "b", rc)], (err: any, out: any, errout: any) => {
    churn();
    done(`execFile ${i} out=${whole(out, "a")} errout=${whole(errout, "b")} err=${describe(err)}`);
  });
  child.on("exit", () => churn());
  child.on("close", () => churn());
  pending++;
  exec(sh("c", "d", rc), (err: any, out: any, errout: any) => {
    churn();
    done(`exec ${i} out=${whole(out, "c")} errout=${whole(errout, "d")} err=${describe(err)}`);
  });
}
pending++;
execFile("/bin/sh", ["-c", "kill -TERM $$"], (err: any, out: any, errout: any) => {
  // code/killed of a signal-killed child and the spawn-failure key set differ
  // from Node for reasons other than rooting: only the made strings are shown.
  done(`signal out=${JSON.stringify(out)} errout=${JSON.stringify(errout)} signal=${err.signal} cmd=${err.cmd}`);
});
pending++;
execFile("/bin/sh", ["-c", sh("e", "f", 0)], { maxBuffer: 100 }, (err: any, out: any, errout: any) => {
  done(`maxBuffer out=${out.length} errout=${errout.length} err=${describe(err)}`);
});
pending++;
execFile("/nonexistent/cproot-x", ["a"], (err: any, out: any, errout: any) => {
  done(`enoent out=${JSON.stringify(out)} errout=${JSON.stringify(errout)} code=${err.code} syscall=${err.syscall} path=${err.path} cmd=${err.cmd}`);
});
