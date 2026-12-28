// A loop over the entries(), keys() or values() of an Array whose prototype
// chain is not the built-in one.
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

class Shelf extends Array<string> {
  keys(): any { return ["shelf"]; }
  values(): any { return new Set(["shelf"]); }
  entries(): any { return new Map([["shelf", 1]]); }
}
both("subclass", Shelf.from(["a"]));
class Plain extends Array<string> {}
both("plain subclass", Plain.from(["a", "b"]));

// The methods come from the first object on the chain that has them.
const held: any = ["a"];
const methods = Object.create(Array.prototype);
methods.entries = () => [["proto", 1]];
Object.setPrototypeOf(held, methods);
both("prototype", held);

// A new name on the built-in prototype replaces no method.
(Array.prototype as any).shelfLabel = "added";
both("added name", ["a", "b"]);
