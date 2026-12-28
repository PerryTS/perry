// An element of a `string[]` that holds an object, or that is past the end: every use
// of it looks at the value, not at the declared type.
const item: any = { valueOf: () => "v", toString: () => "text", length: "long", trim: () => "own" };
const list: string[] = ["a", "b", "c"]; (list as any[])[1] = item;
const same: string[] = ["a", "b"]; (same as any[])[1] = item;
const table: any = { a: 1, text: 2, undefined: 3 };
const str = "ab";
const out: string[] = [];
const note = (name: string, f: () => unknown): void => { try { out.push(name + "=" + String(f())); } catch (e) { out.push(name + "=" + (e as Error).name); } };
function run(i: number, far: number): void {
  note("length", () => list[i].length); note("length+", () => 1 + (list[i].length as any)); note("trim", () => list[i].trim()); note("upper", () => list[i].toUpperCase());
  note("eq", () => list[i] === same[i]); note("eq2", () => list[0] === same[0]); note("eqText", () => list[i] === "text"); note("loose", () => list[i] == "v");
  note("less", () => list[i] < "w"); note("less2", () => list[0] < list[2]); note("less3", () => list[far] < "w");
  note("arg", () => "x text".indexOf(list[i])); note("arg2", () => "x text".startsWith(list[i], 2)); note("replace", () => "text!".replace(list[i], list[i])); note("pad", () => "x".padEnd(3, list[i])); note("split", () => "atextb".split(list[i]).length);
  note("far", () => table[list[far]]); note("farLength", () => list[far].length); note("farEq", () => list[far] === same[far + 1]);
  note("char", () => table[str[far]]); note("charDelete", () => delete table[str[far]]); note("charEq", () => str[far] === str[far + 1]); note("charLess", () => str[far] < "b");
  note("get", () => table[list[i]]); note("delete", () => { delete table[list[i]]; return Object.keys(table).join(); }); note("in", () => list[i] in table);
}
run(1, 7);
console.log(out.slice(0, 12).join(" ")); console.log(out.slice(12).join(" "));

// `s += list[i]` of a string, of an object whose conversion appends to `s`, of other
// values and past the end. `before` keeps the text that `s` had.
function append(value: any, rounds: number): string {
  const parts: string[] = ["a", "a text on the heap"].slice();
  (parts as any[])[1] = value;
  let s = "a start on the heap ";
  const before: string[] = [];
  const writer: any = { valueOf: () => { s += "inner text "; return "outer "; } };
  if (value === "writer") (parts as any[])[1] = writer;
  for (let i = 0; i < rounds; i++) { before.push(s); s += parts[i % 3]; }
  return s + "|" + before.join(",");
}
for (const value of ["text on the heap", item, "writer", undefined, null, 7, NaN, true, 7n]) console.log(append(value, 4));
try { append(Symbol("s"), 2); } catch (error) { console.log((error as Error).name); }

// A character of an element, and the result of a string method on an element. An object
// in the array has methods of its own, which return no string.
const own: any = { 0: "zero", trim: () => 7, slice: () => item, at: () => undefined, split: () => 5, toUpperCase: () => null, length: 3 };
function results(value: any, i: number, j: number): string {
  const names: string[] = ["a", "b,c"].slice(); (names as any[])[1] = value;
  const found: any = { 7: "seven", text: "item", undefined: "none", b: "letter" };
  const got: string[] = [];
  const add = (name: string, f: () => unknown): void => { try { got.push(name + "=" + String(f())); } catch (e) { got.push(name + "=" + (e as Error).name); } };
  add("char", () => names[i][j]); add("char<", () => names[i][j] < "c"); add("char===", () => names[i][j] === "b"); add("char key", () => found[names[i][j]]);
  add("trim", () => names[i].trim()); add("trim.length", () => names[i].trim().length); add("trim key", () => found[names[i].trim()]); add("trim===", () => names[i].trim() === "b,c");
  add("trim let", () => { const t = names[i].trim(); return t.length + "|" + (t + "x") + "|" + (t === "b,c") + "|" + found[t]; });
  add("append", () => { let s = "a start on the heap "; for (let k = 0; k < 3; k++) s += names[i].trim(); return s; });
  add("slice let", () => { const t = names[i].slice(0, 1); return t + "!" + found[t]; }); add("at", () => found[names[i].at(0) as string]);
  add("upper", () => { const t = names[i].toUpperCase(); return t.length + t.charCodeAt(0); });
  add("split", () => names[i].split(",").length); add("split[0]", () => names[i].split(",")[0]);
  add("split let", () => { const parts = names[i].split(","); let n = 0; for (let k = 0; k < parts.length; k++) n += parts[k].length; return n; });
  return got.join(" ");
}
for (const value of ["b,c", " b text on the heap ", own, undefined, null, 7, ["b", "c"], Symbol("s")]) console.log(results(value, 1, 0));
console.log(results("b", 5, 0));
// The error of a character of a missing element names the element's value and the key.
function character(names: string[], i: number): string { return names[i][0]; }
for (const names of [["a"], [null] as any]) { try { character(names, names[0] === null ? 0 : 1); } catch (error) { console.log(String(error)); } }
