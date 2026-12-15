// R-HELD: the max-listeners warning is kept as the process event
// (process.emitWarning's internal slot) and holds the emitter; the host
// hands it to every `warning` listener and the runtime emits
// `removeListener` from removeAllListeners, calls no declaration names.
// Both listeners run.
import { EventEmitter } from "node:events";

class Tally { n = 0; add() { this.n++; return this.n; } }
const tally = new Tally();
const seen: string[] = [];
process.on("warning", (w: any) => {
  tally.add();
  seen.push(`${w.name}:${w.type}:${w.count}:${w.emitter === o}`);
});
const o = new EventEmitter();
o.setMaxListeners(1);
o.on("w", () => {});
o.on("w", () => {});
const r = new EventEmitter();
r.on("removeListener", (n: any) => { tally.add(); seen.push(`rm:${String(n)}`); });
r.on("q1", () => {});
r.on("q2", () => {});
r.removeAllListeners("q1");
r.removeAllListeners();
setTimeout(() => {
  console.log("count:", tally.n);
  console.log("seen:", seen.join("|"));
}, 10);
