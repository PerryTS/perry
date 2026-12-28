// A class is read before its argument or the assigned value awaits: when the read
// throws, nothing after it runs.
let ran = "";
const step = async (n: number) => { ran += n; return n; };
const settle = async (f: () => Promise<unknown>): Promise<string> => {
  ran = "";
  const result = f();
  // The next form starts, and clears `ran`, before this one settles.
  const evaluated = ran;
  let out: string;
  try { out = "value " + String(await result); } catch (e) { out = String(e); }
  return `${out} | ran "${evaluated}"`;
};
const forms = { construct, expression, store, storeExpression, call, heritage };
let started = Promise.resolve();
for (const [label, form] of Object.entries(forms)) {
  // Each form starts before the classes are declared.
  const early = settle(form);
  started = started.then(async () => console.log("early", label, "|", await early));
}
class Box { static n = 0; x: number; constructor(x: number) { this.x = x; } static twice(n: number) { return n * 2; } }
const Crate = class { static n = 0; x: number; constructor(x: number) { this.x = x; } };
started.then(async () => {
  for (const [label, form] of Object.entries(forms)) console.log("late", label, "|", await settle(form));
});

async function construct() { return new Box(await step(1)).x; }
async function expression() { return new Crate(await step(2)).x; }
async function store() { Box.n = await step(3); return Box.n; }
async function storeExpression() { Crate.n = await step(4); return Crate.n; }
async function call() { return Box.twice(await step(5)); }
async function heritage() { class D extends Box { static [await step(6)] = 1; } return new D(6).x; }
