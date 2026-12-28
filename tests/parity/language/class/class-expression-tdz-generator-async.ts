// A generator or an async function that starts before the declarator of a class
// expression has run: each use of the class throws until then, before and after
// a suspension.
const name = (e: unknown) => String(e);
function pull(it: Iterator<unknown>): string {
  const out: string[] = [];
  try {
    for (let step = it.next(); !step.done; step = it.next()) out.push(String(step.value));
  } catch (e) { out.push(name(e)); }
  return out.join(", ");
}
const settle = (p: Promise<unknown>) => p.then((v) => "value " + String(v), name);

const generators = { direct, afterYield, caught, field, store, inLoop, delegated };
const asyncs = { plain, beforeAwait, afterAwait, tryAwait, asyncField, collect };

for (const [label, make] of Object.entries(generators)) console.log("early", label, "|", pull(make()));
// One generator that is between two steps while the declarator runs.
const across = afterYield();
console.log("across", across.next().value);
const early = Object.entries(asyncs).map(([label, run]) => [label, settle(run())] as const);

const Box = class { static count = 1; x: number; constructor(x: number) { this.x = x; } };

console.log("across", across.next().value);
for (const [label, make] of Object.entries(generators)) console.log("late", label, "|", pull(make()));
(async () => {
  for (const [label, result] of early) console.log("early", label, "|", await result);
  for (const [label, run] of Object.entries(asyncs)) console.log("late", label, "|", await settle(run()));
})();

// Declared after the class: there `new Box()` names the class itself.
function* direct() { yield new Box(1).x; }
function* afterYield() { yield "first"; yield new Box(2).x; }
function* caught() { try { yield new Box(3).x; } catch (e) { yield "caught " + name(e); } yield "last"; }
function* field() { yield "first"; yield Box.count; }
function* store() { yield "first"; Box.count = 1; yield Box.count; }
function* inLoop() { for (let i = 0; i < 2; i++) { yield i; yield new Box(i).x; } }
function* delegated() { yield "outer"; yield* direct(); }
async function plain() { return new Box(4).x; }
async function beforeAwait() { const x = new Box(5).x; await null; return x; }
async function afterAwait() { await null; return new Box(6).x; }
async function tryAwait() { try { const x = new Box(7).x; await null; return x; } catch (e) { await null; return "caught " + name(e); } }
async function asyncField() { const n = Box.count; await null; return n; }
async function* asyncGenerator() { yield "first"; yield new Box(8).x; }
async function collect() { const out: unknown[] = []; for await (const v of asyncGenerator()) out.push(v); return out.join(", "); }
