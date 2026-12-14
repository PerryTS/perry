// process.emitWarning hands the warning object itself to every `warning`
// listener: what a listener writes into it is what the program reads later,
// whatever name the call goes through and whenever the listener registered.
import * as ns from "node:process";
import processDefault, { emitWarning } from "node:process";

class Detail {
  level = 1;
}

class Notice {
  count: any = 1;
  kind: "fresh" | "seen" = "fresh";
  nested = new Detail();
}

function makeWarning(label: string): any {
  const w: any = new Error(label);
  w.state = new Notice();
  w.count = 1;
  w.flag = false;
  return w;
}

function show(label: string, w: any) {
  const s = w.state;
  console.log(
    label,
    w.count + 1,
    typeof w.count,
    w.flag ? "flagged" : "plain",
    s.count + 1,
    typeof s.count,
    s.kind === "fresh" ? "fresh" : "seen",
    s.nested.level + 1,
    typeof s.nested.level,
    w.late,
  );
}

const seen: any[] = [];
process.on("warning", (e: any) => {
  seen.push(e);
  if (!e.state) return;
  e.count = "two";
  e.flag = true;
  e.state.count = "n";
  e.state.kind = "seen";
  e.state.nested.level = "deep";
});

const viaCall = makeWarning("call");
process.emitWarning(viaCall);
const viaNamed = makeWarning("named");
emitWarning(viaNamed);
const viaNamespace = makeWarning("namespace");
ns.emitWarning(viaNamespace);
const viaDefault = makeWarning("default");
processDefault.emitWarning(viaDefault);
const { emitWarning: detached } = process;
const viaDetached = makeWarning("detached");
detached(viaDetached);
const key: string = ["emit", "Warning"].join("");
const viaComputed = makeWarning("computed");
(process as any)[key](viaComputed);

const all: [string, any][] = [
  ["call", viaCall],
  ["named", viaNamed],
  ["namespace", viaNamespace],
  ["default", viaDefault],
  ["detached", viaDetached],
  ["computed", viaComputed],
];

// Registered after the calls, before the listeners run.
const p = process;
p.once("warning", (e: any) => {
  e.late = "once";
});
p.addListener("warning", (e: any) => {
  if (e.state) e.late = (e.late ?? "") + "+added";
});

for (const [label, w] of all) show("sync " + label, w);
setTimeout(() => {
  for (const [label, w] of all) show("later " + label, w);
  console.log(seen.length, all.every(([, w], i) => seen[i] === w));
  // A string warning is an Error the runtime makes.
  process.emitWarning("text", { type: "Kind", code: "C1", detail: "more" });
  setTimeout(() => {
    const e = seen[seen.length - 1];
    console.log(e instanceof Error, e.name, e.message, e.code, e.detail, typeof e.late);
  }, 20);
}, 20);
