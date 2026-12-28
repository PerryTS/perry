// A loop over entries(), keys() or values() of a source whose type is not
// declared: each step's value is the view's own, whatever the source is.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));
const show = (value: any) => (value === undefined ? "undefined" : value);

const sparse: any[] = [1, , 3];
const far: any[] = ["near"];
far.length = 4;
const named: any = ["n"];
named.extra = true;
const own: any = {
  entries: () => [["own", 1], ["two", 2]],
  keys: () => ["k1", "k2"],
  values: () => new Set(["v1", "v2"]),
};
const replaced: any = ["hidden"];
replaced.entries = () => [["replaced", 0]];

const sources: Record<string, any> = {
  numbers: [1.5, 2, 3],
  strings: ["a", "b", "c"],
  mixed: ["a", 1, null, undefined, [2, 3]],
  empty: [],
  sparse,
  far,
  named,
  own,
  replaced,
  bytes: new Uint8Array([7, 8, 9]),
  floats: new Float64Array([0.5, 1.5]),
  map: new Map<any, any>([["a", 1], ["b", undefined]]),
  set: new Set<any>(["x", "y"]),
};

const loops: Record<string, (source: any) => any[]> = {
  entry(source) {
    const seen: any[] = [];
    for (const e of source.entries()) seen.push([Array.isArray(e), e.length, show(e[0]), show(e[1])]);
    return seen;
  },
  names(source) {
    const seen: any[] = [];
    for (const [i, v] of source.entries()) seen.push(show(i), show(v));
    return seen;
  },
  second(source) {
    const seen: any[] = [];
    for (const [, v] of source.entries()) seen.push(show(v));
    return seen;
  },
  fallback(source) {
    const seen: any[] = [];
    for (const [i, v = "none"] of source.entries()) seen.push(show(i), v);
    return seen;
  },
  keys(source) {
    const seen: any[] = [];
    for (const k of source.keys()) seen.push(show(k));
    return seen;
  },
  values(source) {
    const seen: any[] = [];
    for (const v of source.values()) seen.push(show(v));
    return seen;
  },
};

for (const name of Object.keys(sources)) {
  for (const loop of Object.keys(loops)) {
    if (name === "replaced" && loop !== "entry" && loop !== "names") continue;
    log(`${name} ${loop}`, ...loops[loop](sources[name]));
  }
}

// Every pair is a new array.
const kept: any[] = [];
for (const e of sources.strings.entries()) kept.push(e);
log("kept", kept, kept[0] !== kept[1]);

// The array is read at each step.
const growing: any = ["g0"];
const steps: any[] = [];
for (const [i, v] of growing.entries()) {
  steps.push([i, v]);
  if (i < 2) growing.push(`g${i + 1}`);
}
log("growing", steps);

// A loop that sums the elements of a numeric array.
let total = 0;
for (const [i, v] of sources.numbers.entries()) total += i * v;
log("total", total);

// The way out of the loop.
function firstLong(source: any): any {
  for (const [i, v] of source.entries()) if (v.length > 1) return [i, v];
  return "none";
}
log("return", firstLong(["a", "bc", "d"]), firstLong(["a"]));

for (const bad of [null, undefined, 1, {}] as any[]) {
  try {
    for (const e of bad.entries()) log("unreachable", e);
  } catch (error) {
    log("throws", error instanceof TypeError);
  }
}
