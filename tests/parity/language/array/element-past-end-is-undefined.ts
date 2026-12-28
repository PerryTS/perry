// Nothing writes the arrays. An index past the end reads `undefined`, which is
// neither the string nor the number the array holds.
const out: string[] = [];
function texts(at: number): void {
  const names: string[] = ["a", "b"];
  out.push("chain " + ("[" + names[at] + "]" + names[0]));
  out.push("eq " + (names[at] === undefined) + " " + typeof names[at]);
  out.push("arg " + "xundefined".indexOf(names[at]));
  try { out.push("len " + names[at].length); } catch (e) { out.push("len " + (e as Error).name); }
}
function set(at: number): void {
  const names: string[] = ["a", "b"];
  const m = new Set<string>(); m.add(names[at]); m.add(names[0]);
  out.push("set " + m.size + " " + m.has(names[at]) + " " + [...m].map((x) => typeof x).join());
}
function map(at: number): void {
  const names: string[] = ["a", "b"];
  const m = new Map<string, number>(); m.set(names[at], 1); m.set(names[0], 2);
  out.push("map " + m.size + " " + m.get(names[at]) + " " + [...m.keys()].map((x) => typeof x).join());
}
function add(n: number): string { return typeof n + " " + (n === undefined) + " " + (n + 1); }
function numbers(at: number): void {
  const a: number[] = [10, 20, 30];
  const v: number = a[at];
  out.push("number " + (v === undefined) + " " + typeof v + " " + (v + 1) + " " + add(a[at]));
}
for (const at of [1, 7]) { texts(at); set(at); map(at); numbers(at); }
for (const line of out) console.log(line);
