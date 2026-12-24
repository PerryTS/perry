// The text of an error that nobody catches names a class as it is written.
import { spawnSync } from "node:child_process";
declare var Shape: any;
function first() { class Shape { constructor() { throw new Error("first"); } } return new Shape(); }
function second() { class Shape { run(depth: number): number { if (depth > 0) return this.run(depth - 1) + depth; throw new Error("second"); } } return new Shape().run(3); }
const which = process.env.STACK_CASE;
if (which === "first") first(); else if (which === "second") second();
else {
  console.log(typeof Shape);
  const own = process.argv[1] && process.argv[1].endsWith(".ts") ? [process.argv[1]] : [];
  for (const name of ["first", "second"]) {
    const child = spawnSync(process.execPath, own, { env: { ...process.env, STACK_CASE: name }, encoding: "utf8" });
    console.log(name, child.status, child.stderr.split("\n").map((line) => /at ((?:new )?Shape[^ ]*)/.exec(line)?.[1]).filter(Boolean).slice(0, 2).join(" < "));
  }
}
