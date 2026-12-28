// A loop over the entries(), keys() or values() of a Map, a Set or an Array:
// what the receiver is, how often it is evaluated, and what changes it while
// the loop runs.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));
type Loop = (source: any, each: (item: any) => void) => void;
const loops: Record<string, Loop> = {
  keys(source, each) { for (const k of source.keys()) each(k); },
  values(source, each) { for (const v of source.values()) each(v); },
  names(source, each) { for (const [k, v] of source.entries()) each([k, v]); },
  pairs(source, each) { for (const pair of source.entries()) each(pair); },
};
const names = Object.keys(loops);

// The receiver is evaluated once, whether the loop calls the method or not.
const makers: Record<string, () => any> = {
  map: () => new Map<any, any>([["a", 1], ["b", undefined]]),
  set: () => new Set<any>(["x", "y"]),
  array: () => ["p", , "r"],
  own: () => ({ keys: () => ["own"], values: () => new Set(["own"]), entries: () => new Map([["own", 1]]) }),
  subclass: () => new (class extends Map<string, number> { keys(): any { return ["mine"].values(); } })([["a", 1]]),
  frozen: () => Object.freeze(["f"]),
  named: () => Object.assign(["n"], { keys: () => ["named"], values: () => ["named"], entries: () => [["named", 0]] }),
};
for (const name of Object.keys(makers)) {
  let reads = 0;
  const holder: any = { get items() { reads++; return makers[name](); }, make() { reads++; return makers[name](); } };
  const list = [makers[name]()];
  const seen: any[] = [];
  for (const k of holder.items.keys()) seen.push(k);
  for (const v of holder.items.values()) seen.push(v);
  for (const [k, v] of holder.items.entries()) seen.push(k, v);
  for (const e of holder.items.entries()) seen.push(e);
  for (const k of holder.make().keys()) seen.push(k);
  for (const [k, v] of holder.make().entries()) seen.push(k, v);
  let at = 0;
  for (const v of list[at++].values()) seen.push(v);
  log(name, reads, at, seen);
}

// `arguments` is no Array.
function own(..._: any[]) {
  try { for (const k of (arguments as any).keys()) log("arguments", k); } catch (error: any) { log("arguments", error.constructor.name); }
}
own(1, 2);

// Entries go and come while the loop runs.
for (const [kind, make] of [["map", () => new Map<any, any>()], ["set", () => new Set<any>()]] as [string, () => any][]) {
  for (const name of names) {
    const source = make();
    const add = (n: number) => (kind === "map" ? source.set(n, `v${n}`) : source.add(n));
    for (let n = 0; n < 100; n++) add(n);
    const seen: any[] = [];
    let step = 0;
    loops[name](source, (item) => {
      seen.push(item);
      if (step === 50) for (let n = 0; n < 90; n++) if (n !== 60) source.delete(n);
      if (step++ === 55) add(200);
    });
    log(`${kind} ${name}`, seen.length, seen.slice(-13));
  }
}
for (const name of names) {
  const source: any[] = [{ n: 0 }, { n: 1 }];
  const seen: any[] = [];
  let step = 0;
  loops[name](source, (item) => {
    seen.push(item);
    if (step++ < 60) source.push({ n: source.length });
    if (step === 30) delete source[40];
    if (step === 62) source.length = 10;
  });
  log(`array ${name}`, seen.length, seen.slice(38, 42), seen.slice(-2), source.length);
}

// The array takes a method of its own after the loop started.
const late: any = ["l0", "l1"];
const lateSeen: any[] = [];
for (const [i, v] of late.entries()) {
  late.entries = () => [["late", 0]];
  late.return = () => { lateSeen.push("closed"); return {}; };
  lateSeen.push(i, v);
  if (i === 1) break;
}
log("late", lateSeen);

// A loop that ends early, by `break` or by an error, inside another loop.
for (const name of Object.keys(makers).slice(0, 3)) {
  const seen: any[] = [];
  for (const k of makers[name]().keys()) {
    try {
      for (const [inner] of makers[name]().entries()) {
        seen.push(k, inner);
        throw new Error("stop");
      }
    } catch (error: any) { seen.push(error.message); }
    for (const v of makers[name]().values()) { seen.push(v); break; }
  }
  log(`${name} early`, seen);
}
