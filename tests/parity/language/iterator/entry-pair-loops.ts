// A loop that takes the [key, value] pair of each entry as one array: every pair
// is a new array of its own, whatever the loop does with it.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

function overMap(source: Map<any, any>): any[] {
  const kept: any[] = [];
  for (const e of source) kept.push(e);
  return kept;
}
function overUntyped(source: any): any[] {
  const kept: any[] = [];
  for (const e of source) kept.push(e);
  return kept;
}
function overEntries(source: any): any[] {
  const kept: any[] = [];
  for (const e of source.entries()) kept.push(e);
  return kept;
}

const map = new Map<any, any>([["a", 1], ["b", { n: 2 }], [undefined, null], [3, [4]]]);
const set = new Set<any>(["x", { n: 1 }, undefined]);
const array: any[] = ["p", { n: 1 }, 2.5];
for (const [name, kept] of [
  ["map", overMap(map)],
  ["map untyped", overUntyped(map)],
  ["map entries", overEntries(map)],
  ["set entries", overEntries(set)],
  ["array entries", overEntries(array)],
  ["map declared, set given", overMap(set as any)],
] as [string, any[]][]) {
  const distinct = new Set(kept).size === kept.length;
  log(name, kept, distinct, kept.every((e) => !Array.isArray(e) || (e.length === 2 && Object.keys(e).length === 2)));
}

// A pair is an ordinary array, and a write to it does not reach the collection.
for (const e of map) { e.push("more"); e[1] = "changed"; if (e[0] === "a") log("written", e, e.length); }
log("map after", [...map]);

// New strings and objects are made while the pairs are kept.
const big = new Map<string, { id: number; text: string }>();
for (let i = 0; i < 20000; i++) big.set(`key ${i}`, { id: i, text: `text ${i}` });
const kept: any[] = [];
let wrong = 0;
for (let round = 0; round < 3; round++) {
  let i = 0;
  for (const e of big) {
    const fresh = `${e[0]}/${e[1].text}`;
    if (fresh !== `key ${i}/text ${i}` || e[1].id !== i) wrong++;
    if (i++ % 1000 === 0) kept.push(e);
  }
  i = 0;
  for (const e of big.entries()) {
    if (e[0] !== `key ${i}` || e[1].id !== i) wrong++;
    if (i++ % 1000 === 0) kept.push(e);
  }
}
log("kept", wrong, kept.length, kept.slice(-2));

// Entries go and come while the loop runs.
function changing(source: Map<any, any>, view: boolean): any[] {
  const seen: any[] = [];
  let step = 0;
  const visit = (e: any) => {
    seen.push(e);
    if (step === 50) for (let n = 0; n < 90; n++) if (n !== 60) source.delete(n);
    if (step++ === 55) source.set(200, "late");
  };
  if (view) for (const e of source.entries()) visit(e);
  else for (const e of source) visit(e);
  return seen;
}
for (const view of [false, true]) {
  const source = new Map<any, any>();
  for (let n = 0; n < 100; n++) source.set(n, `v${n}`);
  const seen = changing(source, view);
  log("changing", view, seen.length, seen.slice(-13));
}
