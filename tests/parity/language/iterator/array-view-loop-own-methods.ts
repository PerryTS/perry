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
