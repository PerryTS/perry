// A loop body that awaits or yields runs in parts. Each part calls the function
// of the current iteration, before and after the suspension.
type Step = (n: number) => string;
const make = (i: number): Step => {
  const held = { name: "f" + i };
  const twice = i * 2;
  switch (i % 4) {
    case 0: return (n) => "plain " + n;
    case 1: return (n) => held.name + " " + n;
    case 2: return (n) => held.name + " " + twice + " " + n;
    default: return function (n: number) { return "bound " + n; }.bind(null);
  }
};
const steps: Step[] = [make(0), make(1), make(2), make(3)];
const out: string[] = [];
const show = (name: string) => { console.log(name, out.join(" | ")); out.length = 0; };

async function awaited(list: Step[]) {
  for (const step of list) { out.push(step(1)); await null; out.push(step(2)); }
}
await awaited(steps);
show("async function");
await awaited(steps.slice(0, 1));
show("one element");

const arrow = async (list: Step[]) => {
  for (const step of list) { out.push(step(1), step(2)); await new Promise<void>((r) => setTimeout(r, 0)); }
};
await arrow(steps);
show("async arrow");

function* yielded(list: Step[]) {
  for (const step of list) { out.push(step(1)); yield 0; out.push(step(2)); }
}
for (const _ of yielded(steps)) {}
show("generator");

class Host {
  async run(list: Step[]) { for (const step of list) { await null; out.push(step(1)); } }
  async *walk(list: Step[]) { for (const step of list) { yield step(1); out.push(step(2)); } }
}
await new Host().run(steps);
show("method");
for await (const text of new Host().walk(steps)) out.push(text);
show("async generator");

async function sources(list: Step[]) {
  for (const step of new Set(list)) { out.push(step(1)); await null; }
  for (const [name, step] of new Map(list.map((f, i): [string, Step] => ["k" + i, f]))) { out.push(name + step(1)); await null; }
  for (const { run } of list.map((run) => ({ run }))) { out.push(run(1)); await null; }
  for await (const step of list) { out.push(step(1)); await null; }
  for (var shared of list) { out.push(shared(1)); await null; }
  let i = 0;
  while (i < list.length) { const step = list[i++]; out.push(step(1)); await null; }
}
await sources(steps);
show("other sources");

async function paths(list: Step[]) {
  const later: Step[] = [];
  for (const step of list) {
    try {
      out.push(step(1));
      if (step === list[1]) continue;
      if (step === list[3]) break;
      await null;
    } finally {
      out.push(step(3));
      await null;
      later.push((n) => step(n));
    }
    for (const inner of list) { out.push(inner(4) + step(4)); if (inner === list[1]) await null; }
  }
  for (const f of later) out.push(f(5));
}
await paths(steps);
show("continue, break, finally, nested, stored");

for (const step of steps) { out.push(step(1)); await null; out.push(step(2)); }
for (var top of steps) { out.push(top(1)); await null; }
show("top level");

// A `var` has one binding, so a generator that the body steps changes it.
function* rebinding(list: Step[]): Generator<() => void> {
  for (var i = 0; i < list.length; i++) {
    var step: Step = list[i];
    yield () => { for (let n = 0; n < 3; n++) { out.push(step(n)); stepped.next(); } };
  }
}
const stepped = rebinding(steps);
stepped.next().value();
show("var changed during the call");
