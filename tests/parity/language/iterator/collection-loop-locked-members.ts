// DEC 250: what a loop over a Map, a Set or an Array reads from the built-in
// prototypes cannot be replaced, before the loop or while it runs. Perry
// differs from node here on purpose: tests/parity/expected holds its output.
const map: any = new Map([[1, "a"], [2, "b"]]);
const set: any = new Set(["x", "y"]);
const list: any = ["p", "q"];
const refused: string[] = [];
function attempt(name: string, change: () => void) {
  try { change(); refused.push(`${name} changed`); } catch (error: any) { refused.push(`${name} ${error.constructor.name}`); }
}
const mine = () => ["mine"].values();
const mapSteps: any = Object.getPrototypeOf(map.keys());
const setSteps: any = Object.getPrototypeOf(set.keys());
const done = () => ({ done: true, value: undefined });

attempt("Map.prototype.keys", () => { Map.prototype.keys = mine as any; });
attempt("Map.prototype[Symbol.iterator]", () => { (Map.prototype as any)[Symbol.iterator] = mine; });
attempt("Set.prototype.values", () => { Set.prototype.values = mine as any; });
attempt("Array.prototype.entries", () => { Array.prototype.entries = mine as any; });
attempt("map next", () => { mapSteps.next = done; });
attempt("map return", () => { mapSteps.return = done; });
attempt("set next", () => { setSteps.next = done; });
attempt("set return", () => { setSteps.return = done; });
console.log(refused.splice(0).join("\n"));

const seen: any[] = [];
for (const [k, v] of map) {
  seen.push(k, v);
  attempt("during map", () => { mapSteps.next = done; });
}
for (const k of map.keys()) {
  seen.push(k);
  attempt("during map.keys", () => { mapSteps.next = done; });
}
for (const v of set) {
  seen.push(v);
  attempt("during set", () => { setSteps.next = done; });
}
for (const v of set.values()) {
  seen.push(v);
  attempt("during set.values", () => { setSteps.return = done; });
  break;
}
for (const [i, v] of list.entries()) seen.push(i, v);
console.log(refused.join("\n"));
console.log(seen.join(","));
