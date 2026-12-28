// An element of a `string[]` and a character of a string, for every kind of value the
// read can give: each use looks at the value. The same uses stand in a function, a
// generator, an async function and an async generator.
const symbol: any = Symbol("s");
const item: any = { valueOf: () => "v", toString: () => "text" };
const kinds: [string, any][] = [
  ["string", "b"], ["long string", "a string on the heap"], ["undefined", undefined], ["null", null], ["number", 7],
  ["NaN", NaN], ["boolean", true], ["bigint", 7n], ["object", item], ["symbol", symbol], ["hole", null],
];
const fresh = (): any => ({ a: 1, b: 2, text: 3, undefined: 4, null: 5, 7: 6, NaN: 8, true: 9, "a string on the heap": 10, [symbol]: 11 });
const keys = (o: any): string => Object.keys(o).join() + Object.getOwnPropertySymbols(o).length;
const hole = {};
const base: string[] = ["a", "b", "c"];
function put(list: any[], value: any): void {
  list[1] = value; list[2] = value;
  if (value === hole) { delete list[1]; delete list[2]; }
}
function pick(name: string): string { switch (name) { case "a": return "A"; case "b": return "B"; default: return "none"; } }
const text = "abc";
const other: string = "a";

function plain(value: any, i: number, j: number): string {
  const names: string[] = base.slice();
  put(names, value);
  const table = fresh();
  const out: string[] = [];
  
  try { out.push("===:" + String(names[i] === names[j])); } catch (error) { out.push("===:" + (error as Error).name); }
  try { out.push("!==:" + String(names[i] !== names[j])); } catch (error) { out.push("!==:" + (error as Error).name); }
  try { out.push("===text:" + String(names[i] === "a")); } catch (error) { out.push("===text:" + (error as Error).name); }
  try { out.push("text!==:" + String(other !== names[i])); } catch (error) { out.push("text!==:" + (error as Error).name); }
  try { out.push("<:" + String(names[i] < names[j])); } catch (error) { out.push("<:" + (error as Error).name); }
  try { out.push(">=:" + String(names[i] >= "b")); } catch (error) { out.push(">=:" + (error as Error).name); }
  try { out.push("switch:" + String(pick(names[i]))); } catch (error) { out.push("switch:" + (error as Error).name); }
  try { out.push("read:" + String(table[names[i]])); } catch (error) { out.push("read:" + (error as Error).name); }
  try { out.push("in:" + String(names[i] in table)); } catch (error) { out.push("in:" + (error as Error).name); }
  try { out.push("length:" + String(names[i].length)); } catch (error) { out.push("length:" + (error as Error).name); }
  try { out.push("chars:" + String(text[i] === text[j])); } catch (error) { out.push("chars:" + (error as Error).name); }
  try { out.push("char <:" + String(text[i] < "b")); } catch (error) { out.push("char <:" + (error as Error).name); }
  try { out.push("char key:" + String(table[text[i]])); } catch (error) { out.push("char key:" + (error as Error).name); }
  
  switch (names[i]) { case names[j]: out.push("switch:same"); break; case "a": out.push("switch:A"); break; default: out.push("switch:none"); }
  table[names[i]] = 0; out.push("write:" + keys(table) + Object.values(table).join());
  out.push("delete:" + delete table[names[i]] + keys(table));
  out.push("char delete:" + delete table[text[i]] + keys(table));
  return out.join(" ");
}

function* generator(value: any, i: number, j: number): Generator<undefined, string> {
  const names: string[] = base.slice();
  put(names, value);
  const table = fresh();
  const out: string[] = [];
  yield;
  try { out.push("===:" + String(names[i] === names[j])); } catch (error) { out.push("===:" + (error as Error).name); }
  try { out.push("!==:" + String(names[i] !== names[j])); } catch (error) { out.push("!==:" + (error as Error).name); }
  try { out.push("===text:" + String(names[i] === "a")); } catch (error) { out.push("===text:" + (error as Error).name); }
  try { out.push("text!==:" + String(other !== names[i])); } catch (error) { out.push("text!==:" + (error as Error).name); }
  try { out.push("<:" + String(names[i] < names[j])); } catch (error) { out.push("<:" + (error as Error).name); }
  try { out.push(">=:" + String(names[i] >= "b")); } catch (error) { out.push(">=:" + (error as Error).name); }
  try { out.push("switch:" + String(pick(names[i]))); } catch (error) { out.push("switch:" + (error as Error).name); }
  try { out.push("read:" + String(table[names[i]])); } catch (error) { out.push("read:" + (error as Error).name); }
  try { out.push("in:" + String(names[i] in table)); } catch (error) { out.push("in:" + (error as Error).name); }
  try { out.push("length:" + String(names[i].length)); } catch (error) { out.push("length:" + (error as Error).name); }
  try { out.push("chars:" + String(text[i] === text[j])); } catch (error) { out.push("chars:" + (error as Error).name); }
  try { out.push("char <:" + String(text[i] < "b")); } catch (error) { out.push("char <:" + (error as Error).name); }
  try { out.push("char key:" + String(table[text[i]])); } catch (error) { out.push("char key:" + (error as Error).name); }
  yield;
  switch (names[i]) { case names[j]: out.push("switch:same"); break; case "a": out.push("switch:A"); break; default: out.push("switch:none"); }
  table[names[i]] = 0; out.push("write:" + keys(table) + Object.values(table).join());
  out.push("delete:" + delete table[names[i]] + keys(table));
  out.push("char delete:" + delete table[text[i]] + keys(table));
  return out.join(" ");
}

async function asynchronous(value: any, i: number, j: number): Promise<string> {
  const names: string[] = base.slice();
  put(names, value);
  const table = fresh();
  const out: string[] = [];
  await null;
  try { out.push("===:" + String(names[i] === names[j])); } catch (error) { out.push("===:" + (error as Error).name); }
  try { out.push("!==:" + String(names[i] !== names[j])); } catch (error) { out.push("!==:" + (error as Error).name); }
  try { out.push("===text:" + String(names[i] === "a")); } catch (error) { out.push("===text:" + (error as Error).name); }
  try { out.push("text!==:" + String(other !== names[i])); } catch (error) { out.push("text!==:" + (error as Error).name); }
  try { out.push("<:" + String(names[i] < names[j])); } catch (error) { out.push("<:" + (error as Error).name); }
  try { out.push(">=:" + String(names[i] >= "b")); } catch (error) { out.push(">=:" + (error as Error).name); }
  try { out.push("switch:" + String(pick(names[i]))); } catch (error) { out.push("switch:" + (error as Error).name); }
  try { out.push("read:" + String(table[names[i]])); } catch (error) { out.push("read:" + (error as Error).name); }
  try { out.push("in:" + String(names[i] in table)); } catch (error) { out.push("in:" + (error as Error).name); }
  try { out.push("length:" + String(names[i].length)); } catch (error) { out.push("length:" + (error as Error).name); }
  try { out.push("chars:" + String(text[i] === text[j])); } catch (error) { out.push("chars:" + (error as Error).name); }
  try { out.push("char <:" + String(text[i] < "b")); } catch (error) { out.push("char <:" + (error as Error).name); }
  try { out.push("char key:" + String(table[text[i]])); } catch (error) { out.push("char key:" + (error as Error).name); }
  await null;
  switch (names[i]) { case names[j]: out.push("switch:same"); break; case "a": out.push("switch:A"); break; default: out.push("switch:none"); }
  table[names[i]] = 0; out.push("write:" + keys(table) + Object.values(table).join());
  out.push("delete:" + delete table[names[i]] + keys(table));
  out.push("char delete:" + delete table[text[i]] + keys(table));
  return out.join(" ");
}

async function* asyncGenerator(value: any, i: number, j: number): AsyncGenerator<null, string> {
  const names: string[] = base.slice();
  put(names, value);
  const table = fresh();
  const out: string[] = [];
  yield await null;
  try { out.push("===:" + String(names[i] === names[j])); } catch (error) { out.push("===:" + (error as Error).name); }
  try { out.push("!==:" + String(names[i] !== names[j])); } catch (error) { out.push("!==:" + (error as Error).name); }
  try { out.push("===text:" + String(names[i] === "a")); } catch (error) { out.push("===text:" + (error as Error).name); }
  try { out.push("text!==:" + String(other !== names[i])); } catch (error) { out.push("text!==:" + (error as Error).name); }
  try { out.push("<:" + String(names[i] < names[j])); } catch (error) { out.push("<:" + (error as Error).name); }
  try { out.push(">=:" + String(names[i] >= "b")); } catch (error) { out.push(">=:" + (error as Error).name); }
  try { out.push("switch:" + String(pick(names[i]))); } catch (error) { out.push("switch:" + (error as Error).name); }
  try { out.push("read:" + String(table[names[i]])); } catch (error) { out.push("read:" + (error as Error).name); }
  try { out.push("in:" + String(names[i] in table)); } catch (error) { out.push("in:" + (error as Error).name); }
  try { out.push("length:" + String(names[i].length)); } catch (error) { out.push("length:" + (error as Error).name); }
  try { out.push("chars:" + String(text[i] === text[j])); } catch (error) { out.push("chars:" + (error as Error).name); }
  try { out.push("char <:" + String(text[i] < "b")); } catch (error) { out.push("char <:" + (error as Error).name); }
  try { out.push("char key:" + String(table[text[i]])); } catch (error) { out.push("char key:" + (error as Error).name); }
  yield await null;
  switch (names[i]) { case names[j]: out.push("switch:same"); break; case "a": out.push("switch:A"); break; default: out.push("switch:none"); }
  table[names[i]] = 0; out.push("write:" + keys(table) + Object.values(table).join());
  out.push("delete:" + delete table[names[i]] + keys(table));
  out.push("char delete:" + delete table[text[i]] + keys(table));
  return out.join(" ");
}

async function main(): Promise<void> {
  for (const [kind, held] of kinds) {
    const value = kind === "hole" ? hole : held;
    for (const [i, j] of [[1, 2], [1, 0], [7, 8]]) {
      const expected = plain(value, i, j);
      if (i === 1 || kind === "string") console.log(kind, i, j, expected);
      const steps = generator(value, i, j);
      let step = steps.next();
      while (!step.done) step = steps.next();
      const asyncSteps = asyncGenerator(value, i, j);
      let asyncStep = await asyncSteps.next();
      while (!asyncStep.done) asyncStep = await asyncSteps.next();
      const results: [string, string][] = [["generator", step.value as string], ["async", await asynchronous(value, i, j)], ["async generator", asyncStep.value as string]];
      for (const [name, result] of results) if (result !== expected) console.log("DIFFERENT in", name, kind, i, j, result);
    }
  }
}
main().then(() => console.log("done"));
