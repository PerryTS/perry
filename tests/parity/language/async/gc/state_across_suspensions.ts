// Everything an async function holds must be the same value after each await:
// the saved state is a root, and it is written again at every suspension.
const out: string[] = [];
const churn = () => {
  let s = "";
  for (let i = 0; i < 40; i++) s += { i, t: "x" + i }.t;
  return s.length;
};

async function values(a: number, b: string, c = { deep: [a, b] }, ...rest: any[]) {
  let n = a;
  const text = b + "!";
  const big = 10n ** 20n + BigInt(a);
  const sym = Symbol("s" + a);
  let list = [a, b, c];
  await null;
  churn();
  n += 1.5;
  list = [...list, rest.length];
  await Promise.resolve(n);
  churn();
  c.deep.push(text);
  await new Promise((r) => setTimeout(r, 0));
  churn();
  return [n, text, String(big), String(sym), JSON.stringify(list), JSON.stringify(c), rest.join("|"), a, b].join(";");
}

function legacy(this: any, _x: number) {
  const f = async () => {
    await null;
    churn();
    const first = arguments[0];
    await null;
    return [this.name, first, arguments.length].join(",");
  };
  return f();
}

async function own(this: any, _p?: any) {
  await null;
  churn();
  arguments[0].n++;
  await null;
  return this.k + ":" + arguments[0].n + ":" + arguments.length;
}

class Base {
  tag = "base";
  #secret = { v: 7 };
  async hello(x: string) {
    await null;
    churn();
    return "hello " + x + " " + this.tag + this.#secret.v;
  }
  static async make(n: number) {
    await null;
    return this.name + n;
  }
}
class Derived extends Base {
  target: any;
  ready: Promise<string>;
  constructor() {
    super();
    this.tag = "derived";
    this.ready = (async () => {
      await null;
      churn();
      const t = new.target;
      await null;
      return t === Derived ? "new.target kept" : "lost";
    })();
  }
  async hello(x: string) {
    await null;
    const first = await super.hello(x);
    churn();
    await null;
    return first + "/" + (await super.hello(x + "2"));
  }
}

async function many(count: number) {
  let sum = 0;
  let last: any = { v: 0 };
  const seen: (() => string)[] = [];
  for (let i = 0; i < count; i++) {
    const held = { v: i, text: "t" + i };
    seen.push(() => held.text + i);
    if (i % 3 === 0) await null;
    else if (i % 3 === 1) await Promise.resolve(held);
    else await new Promise<void>((r) => queueMicrotask(r));
    if (i % 5 === 0) churn();
    sum += held.v + last.v;
    last = held;
  }
  return sum + " " + last.text + " " + seen.map((f) => f()).join(",");
}

async function nested(depth: number, path: object[]): Promise<string> {
  const here = { depth };
  await null;
  if (depth === 0) return path.length + "";
  const below = await nested(depth - 1, [...path, here]);
  churn();
  return below + here.depth;
}

const top = { at: "top" };
await null;
churn();
out.push(top.at + (await Promise.resolve("-level")));
out.push(await values(1, "b", undefined, "r1", "r2"));
out.push(await values(2, "ü€", { deep: [] }));
out.push(await legacy.call({ name: "me" }, 42));
out.push(await (own as any).call({ k: "kk" }, { n: 1 }, 2, 3));
const d = new Derived();
out.push(await d.ready, await d.hello("w"), await Derived.make(3));
out.push(await many(20));
out.push(await nested(12, []));

// Thousands of calls that wait at the same time, each with its own state.
let open: () => void = () => {};
const gate = new Promise<void>((r) => (open = r));
const waiting = Array.from({ length: 3000 }, async (_, i) => {
  const mine = { i, s: "s" + i };
  await null;
  await gate;
  mine.i++;
  await null;
  return mine.s + mine.i;
});
await null;
churn();
open();
const all = await Promise.all(waiting);
out.push(all.length + all[0] + all[1499] + all[2999]);
let bad = 0;
all.forEach((v, i) => v === "s" + i + (i + 1) || bad++);
out.push("bad " + bad);
console.log(out.join("\n"));
