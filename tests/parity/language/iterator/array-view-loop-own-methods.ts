// A loop over the entries(), keys() or values() of an Array that has a method of
// its own. Nothing here changes the prototype of an Array, so the compiler keeps
// what it knows of how the program iterates one.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

function untyped(source: any): any[] {
  const seen: any[] = [];
  for (const k of source.keys()) seen.push(k);
  for (const v of source.values()) seen.push(v);
  for (const [k, v] of source.entries()) seen.push(k, v);
  for (const pair of source.entries()) seen.push(pair);
  return seen;
}
function typed(source: string[]): any[] {
  const seen: any[] = [];
  for (const k of source.keys()) seen.push(k);
  for (const v of source.values()) seen.push(v);
  for (const [k, v] of source.entries()) seen.push(k, v);
  for (const pair of source.entries()) seen.push(pair);
  return seen;
}
const both = (name: string, source: any) => log(name, untyped(source), typed(source));

both("plain", ["a", "b"]);
both("empty", []);

const labelled: any = ["a"];
labelled.label = "l";
both("other name", labelled);

const keys: any = ["a"];
keys.keys = () => ["own"];
both("own keys", keys);

const values: any = ["a"];
values.values = () => ["own"];
both("own values", values);

const entries: any = ["a"];
entries.entries = () => [["own", 1]];
both("own entries", entries);

// A member that comes while a loop runs changes the next loop only.
const late: any = ["l0", "l1"];
const lateSeen: any[] = [];
for (let round = 0; round < 2; round++) {
  for (const [k, v] of late.entries()) {
    late.entries = () => [["late", round]];
    lateSeen.push(k, v);
  }
}
delete late.entries;
for (const [k, v] of late.entries()) lateSeen.push(k, v);
log("late", lateSeen);

// keys() reads the length at every step, and no element.
const guarded = () => {
  const source: any = ["g0", "g1", "g2"];
  let reads = 0;
  const guard = () => Object.defineProperty(source, "1", { get() { reads++; return "got"; } });
  return { source, guard, reads: () => reads };
};
{
  const { source, guard, reads } = guarded();
  const seen: any[] = [];
  for (const k of source.keys()) {
    if (k === 0) guard();
    seen.push(k);
  }
  log("getter under keys", seen, reads());
}
{
  const { source, guard, reads } = guarded();
  const seen: any[] = [];
  for (const v of source.values()) {
    if (v === "g0") guard();
    seen.push(v);
  }
  log("getter under values", seen, reads());
}
{
  const { source, guard, reads } = guarded();
  const seen: any[] = [];
  for (const [k, v] of source.entries()) {
    if (k === 0) guard();
    seen.push(k, v);
  }
  log("getter under entries", seen, reads());
}
{
  const source: string[] = ["t0", "t1"];
  let reads = 0;
  const seen: any[] = [];
  for (const k of source.keys()) {
    if (k === 0) Object.defineProperty(source, "1", { get() { reads++; return "got"; } });
    seen.push(k);
  }
  log("getter under typed keys", seen, reads);
}

const holes: any = [, "h1", , "h3"];
holes.length = 6;
both("holes", holes);

const changes: [string, (source: any, k: number) => void][] = [
  ["grows", (source, k) => { if (k < 40) source.push(k); }],
  ["shrinks", (source, k) => { if (k === 1) source.length = 2; }],
  ["empties", (source) => { source.length = 0; }],
  ["shrinks and grows", (source, k) => { if (k === 1) { source.length = 1; source.push("x", "y"); } }],
];
for (const [name, change] of changes) {
  const source: any = ["c0", "c1", "c2", "c3"];
  const seen: any[] = [];
  for (const k of source.keys()) {
    change(source, k);
    seen.push(k);
  }
  const typedSource: string[] = ["c0", "c1", "c2", "c3"];
  const typedSeen: any[] = [];
  for (const k of typedSource.keys()) {
    change(typedSource, k);
    typedSeen.push(k);
  }
  log(name, seen, typedSeen);
}
