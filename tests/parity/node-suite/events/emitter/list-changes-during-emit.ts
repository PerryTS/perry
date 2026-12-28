// The walk of a listener list sees a copy: what a listener adds, removes or
// replaces shows in the next emit only.
import { EventEmitter } from "node:events";

function log(label: string, e: EventEmitter, event: string | symbol) {
  const seen: string[] = [];
  (e as any).seen = seen;
  const had = e.emit(event, seen);
  console.log(label, had, seen.join(","), e.listenerCount(event));
}
const named = (name: string) => (seen: string[]) => void seen.push(name);

for (const count of [1, 2, 3]) {
  const e = new EventEmitter();
  const added = named("added");
  e.on("x", (seen: string[]) => {
    seen.push("adder");
    e.on("x", added);
    e.prependListener("x", added);
  });
  for (let i = 1; i < count; i++) e.on("x", named("tail" + i));
  log("add " + count, e, "x");
  log("add again " + count, e, "x");
}

for (const count of [2, 3, 4]) {
  const e = new EventEmitter();
  const tails: ((seen: string[]) => void)[] = [];
  e.on("x", (seen: string[]) => {
    seen.push("remover");
    for (const t of tails) e.off("x", t);
  });
  for (let i = 1; i < count; i++) {
    const t = named("tail" + i);
    tails.push(t);
    e.on("x", t);
  }
  log("remove " + count, e, "x");
  log("remove again " + count, e, "x");
}

{
  const e = new EventEmitter();
  e.on("x", (seen: string[]) => {
    seen.push("clear");
    e.removeAllListeners("x");
  });
  e.on("x", named("second"));
  log("clear", e, "x");
  log("clear again", e, "x");
}
{
  const e = new EventEmitter();
  e.once("x", named("o1"));
  e.on("x", named("stay"));
  e.once("x", named("o2"));
  e.prependOnceListener("x", named("o0"));
  log("once", e, "x");
  log("once again", e, "x");
}
{
  // An emit inside an emit, with a change between the two.
  const e = new EventEmitter();
  let depth = 0;
  e.on("x", (seen: string[]) => {
    seen.push("in" + depth);
    if (depth < 2) {
      depth++;
      e.on("x", named("late" + depth));
      e.emit("x", seen);
      depth--;
    }
    seen.push("out" + depth);
  });
  e.on("x", named("b"));
  log("nested", e, "x");
}
{
  // A listener that throws leaves the list as an ordinary walk does: a later
  // change copies nothing and the count is back to zero.
  const e = new EventEmitter();
  let bad = true;
  e.on("x", named("first"));
  e.on("x", () => {
    if (bad) throw new Error("listener");
  });
  e.on("x", named("last"));
  const seen: string[] = [];
  try {
    e.emit("x", seen);
  } catch (err) {
    console.log("threw", (err as Error).message, seen.join());
  }
  const before = (e as any)._events.x;
  e.on("x", named("after"));
  console.log("same list", before === (e as any)._events.x);
  bad = false;
  log("after throw", e, "x");
  e.on("x", function change() {
    const held = (e as any)._events.x;
    e.on("x", named("inside"));
    console.log("copied", held !== (e as any)._events.x);
    e.off("x", change);
  });
  log("copy", e, "x");
}
{
  const e = new EventEmitter();
  const events: string[] = [];
  e.on("newListener", (name, fn) => events.push("new " + String(name) + " " + typeof fn + " " + e.listenerCount(name)));
  e.on("removeListener", (name) => events.push("removed " + String(name) + " " + e.listenerCount(name)));
  const f = () => {};
  e.on("x", f);
  e.on("x", f);
  e.once("x", f);
  e.off("x", f);
  e.removeAllListeners("x");
  console.log(events.join(";"));
  console.log(e.rawListeners("newListener").length, e.eventNames().join());
}
{
  const e = new EventEmitter();
  const f = () => {};
  e.once("x", f);
  e.on("x", f);
  console.log(e.listeners("x").every((l) => l === f), e.rawListeners("x").map((l) => l === f).join());
  console.log((e.rawListeners("x")[0] as any).listener === f);
}
