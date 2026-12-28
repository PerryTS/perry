// for-of over a Map, its keys(), values() and entries() steps the live Map.
type Loop = (m: Map<any, any>, step: (k: any, v: any) => string | void) => string;

const loops: Record<string, Loop> = {
  pairs(m, step) {
    let out = "";
    for (const [k, v] of m) {
      const r = step(k, v);
      if (r === "break") break;
      if (r === "continue") continue;
      out += `${String(k)}=${String(v)};`;
    }
    return out;
  },
  onlyValue(m, step) {
    let out = "";
    for (const [, v] of m) {
      if (step(null, v) === "break") break;
      out += `${String(v)};`;
    }
    return out;
  },
  onlyKey(m, step) {
    let out = "";
    for (const [k] of m.entries()) {
      if (step(k, 0) === "break") break;
      out += `${String(k)};`;
    }
    return out;
  },
  entry(m, step) {
    let out = "";
    for (const e of m.entries()) {
      if (step(e[0], e[1]) === "break") break;
      out += `${e.length}:${String(e[0])}:${String(e[1])};`;
    }
    return out;
  },
  keys(m, step) {
    let out = "";
    for (const k of m.keys()) {
      if (step(k, 0) === "break") break;
      out += `${String(k)};`;
    }
    return out;
  },
  values(m, step) {
    let out = "";
    for (const v of m.values()) {
      if (step(null, v) === "break") break;
      out += `${String(v)};`;
    }
    return out;
  },
};

const fresh = () => new Map<any, any>([["a", 1], ["b", 2], ["c", 3], ["d", 4]]);

for (const name of Object.keys(loops)) {
  const loop = loops[name];
  const steps: Record<string, (m: Map<any, any>) => (k: any, v: any) => string | void> = {
    nothing: () => () => {},
    deleteCurrent: (m) => (k) => void m.delete(k),
    deleteLater: (m) => () => void (m.delete("c"), m.delete("d")),
    deleteAndAdd: (m) => (k) => void (k === "b" && m.delete("a") && m.set("a", 9)),
    addTwo: (m) => () => void (m.size < 6 && m.set(m.size, "new")),
    clear: (m) => () => m.clear(),
    clearAndAdd: (m) => () => void (m.has("a") && (m.clear(), m.set("z", 26))),
    breaks: () => (k, v) => (k === "b" || (k === null && v === 2) ? "break" : undefined),
  };
  for (const s of Object.keys(steps)) {
    const m = fresh();
    console.log(name, s, loop(m, steps[s](m)), [...m.keys()].join());
  }
}

function find(m: Map<string, number>, n: number): string {
  for (const [k, v] of m) if (v === n) return k;
  return "none";
}
const plain = new Map<string, number>();
for (let i = 0; i < 40; i++) plain.set("k" + i, i);
console.log(find(plain, 7), find(plain, 99));

const thrown = new Map([["x", 1], ["y", 2]]);
try {
  for (const [k, v] of thrown) {
    if (v === 2) throw new Error("at " + k);
  }
} catch (e: any) {
  console.log(e.message);
}

const own: any = new Map([[1, 2], [3, 4]]);
own[Symbol.iterator] = function* () {
  yield [7, 8];
};
own.keys = () => ["own keys"];
own.entries = () => [["own", "entries"]];
for (const [k, v] of own) console.log(k, v);
for (const k of own.keys()) console.log(k);
for (const [k, v] of own.entries()) console.log(k, v);
for (const v of own.values()) console.log(v);

class Counted extends Map<any, any> {
  steps = 0;
  *[Symbol.iterator](): any {
    for (const e of super.entries()) {
      this.steps++;
      yield [e[0], e[1] * 10];
    }
  }
  keys(): any {
    return ["sub"];
  }
}
const counted = new Counted([["a", 1], ["b", 2]]);
for (const [k, v] of counted) console.log(k, v, counted.steps);
for (const k of counted.keys()) console.log(k);
for (const [k, v] of counted.entries()) console.log(k, v);
class Bare extends Map {}
const bare = new Bare([["q", 5]]);
for (const [k, v] of bare) console.log(k, v);
for (const v of bare.values()) console.log(v);

// A name that is bound to something else beside a Map, or shadowed.
let either: any = new Map([["m", 1]]);
for (const [k, v] of either) console.log(k, v);
either = [["n", 2]];
for (const [k, v] of either) console.log(k, v);
function shadow(plain: any) {
  for (const [k, v] of plain) console.log(k, v);
}
shadow(["ab"]);
for (const bad of [undefined, 5, {}] as any[]) {
  try {
    for (const [k] of bad) console.log(k);
  } catch (e: any) {
    console.log(e.name);
  }
}

// Without an annotation: a view of the Map's own, of a subclass, in a field.
const bareOwn = new Map([[1, 2]]);
Object.assign(bareOwn, { keys: () => ["bare own"], values: () => ["bare value"] });
for (const k of bareOwn.keys()) console.log(k);
for (const v of bareOwn.values()) console.log(v);
let later2 = new Map<any, any>([["first", 1]]);
const viewKeys = () => {
  let out = "";
  for (const k of later2.keys()) out += k + ";";
  for (const [k, v] of later2.entries()) out += k + v + ";";
  return out;
};
console.log(viewKeys());
later2 = counted;
console.log(viewKeys());
class Fields {
  open = new Map<string, number>([["o", 1]]);
  #shut = new Map<string, number>([["s", 2]]);
  swap(m: any) {
    this.open = m;
    this.#shut = m;
  }
  read() {
    let out = "";
    for (const k of this.open.keys()) out += k + ";";
    for (const k of this.#shut.keys()) out += k + ";";
    for (const [k, v] of this.#shut) out += k + v + ";";
    return out;
  }
}
const fields = new Fields();
console.log(fields.read());
fields.swap(counted);
console.log(fields.read());
fields.swap({ keys: () => "xy", *[Symbol.iterator]() { yield ["z", 0]; } });
console.log(fields.read());

const caught: Array<() => string> = [];
for (const [k, v] of new Map([["p", 1], ["q", 2]])) caught.push(() => k + v);
console.log(caught.map((f) => f()).join());

function* walk(m: Map<string, number>) {
  for (const [k, v] of m) {
    const got: any = yield k + v;
    if (got) m.set(got, v + 10);
  }
}
const g = walk(new Map([["g", 1], ["h", 2]]));
console.log(g.next().value, g.next("i").value, g.next().value, g.next().done);

const table = new Map<string, { n: number; s: string }>();
for (let i = 0; i < 300; i++) table.set("key" + i, { n: i, s: "s" + i });
let kept: string[] = [];
let sum = 0;
for (let round = 0; round < 3; round++) {
  kept = [];
  for (const [k, v] of table) {
    const garbage = new Array(20).fill(k + v.s);
    if (v.n % 100 === 0) kept.push(garbage[3] + v.s);
    sum += v.n;
  }
  for (const v of table.values()) sum += v.s.length;
  for (const k of table.keys()) sum += k.length;
}
console.log(sum, kept.join());

async function later(m: Map<string, Promise<number>>) {
  let out = "";
  for (const [k, v] of m) {
    const n = await v;
    if (n === 1) m.set("late", Promise.resolve(3));
    out += k + n;
  }
  return out;
}
later(new Map([["a", Promise.resolve(1)], ["b", Promise.resolve(2)]])).then((r) => console.log(r));
