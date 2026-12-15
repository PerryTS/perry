// R-HELD: with captureRejections the runtime emits `error` (or calls the
// emitter's Symbol.for("nodejs.rejection") method) when an async listener
// rejects; no declaration names that call. Both handlers run.
import { EventEmitter } from "node:events";

class Box { v = 0; set(x: number) { this.v = x; return this; } }
const box = new Box();
const cr = new EventEmitter({ captureRejections: true });
cr.on("error", (er: any) => { box.set(1); console.log("captured", er.message); });
cr.on("ev", async () => { throw new Error("async boom"); });
cr.emit("ev");
const cr2: any = new EventEmitter({ captureRejections: true });
cr2[Symbol.for("nodejs.rejection")] = (er: any, ev: any) => { box.set(box.v + 1); console.log("custom", er.message, ev); };
cr2.on("ev2", async () => { throw new Error("c2"); });
cr2.emit("ev2");
setTimeout(() => console.log("box", box.v), 10);
