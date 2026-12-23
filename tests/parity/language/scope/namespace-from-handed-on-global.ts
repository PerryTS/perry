// The global object is handed on, and a built-in member is replaced through it
// under run-time keys. The call written by name runs the replacement, or the
// store throws: it is never ignored.
const key = (name: string): string => process.argv[7] ?? name;
const answer = () => "replaced";
const calls: [string, string, () => unknown][] = [
  ["Math", "abs", () => Math.abs(-3)],
  ["JSON", "parse", () => JSON.parse("[1]")],
  ["Reflect", "ownKeys", () => Reflect.ownKeys({ a: 1 })],
  ["Promise", "resolve", () => Promise.resolve(1)],
  ["Array", "isArray", () => Array.isArray([1])],
  ["Date", "now", () => Date.now()],
];
function replace(root: any, holder: string, member: string, value: unknown): boolean {
  try {
    root[key(holder)][key(member)] = value;
    return true;
  } catch (e) {
    return !(e instanceof TypeError);
  }
}
for (const [holder, member, call] of calls) {
  const own = (globalThis as any)[holder as "Math"][member as "abs"];
  const stored = replace(globalThis, holder, member, answer);
  const used = call() === "replaced";
  console.log(holder, member, "ignored:", stored && !used);
  if (stored) replace(globalThis, holder, member, own);
}
// The member's name is in the source.
function named(root: any) {
  root.Math.max = answer;
}
named(globalThis);
console.log(Math.max(1, 2));
