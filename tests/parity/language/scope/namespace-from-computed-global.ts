// A built-in namespace or constructor read off the global object under a key
// that only exists at run time: a store through it replaces the member, and a
// call written by name runs the replacement.
const g: any = globalThis;
const key = (name: string): string => process.argv[7] ?? name;
const answer = () => "replaced";

const calls: [string, string, () => unknown][] = [
  ["Math", "abs", () => Math.abs(-3)],
  ["JSON", "parse", () => JSON.parse("[1]")],
  ["Reflect", "ownKeys", () => Reflect.ownKeys({ a: 1 })],
  ["Promise", "resolve", () => Promise.resolve(1)],
  ["Promise", "all", () => Promise.all([])],
  ["Array", "isArray", () => Array.isArray([1])],
  ["Array", "of", () => Array.of(1)],
  ["Date", "now", () => Date.now()],
  ["Number", "isInteger", () => Number.isInteger(1)],
  ["String", "fromCharCode", () => String.fromCharCode(65)],
  ["Symbol", "keyFor", () => Symbol.keyFor(Symbol.iterator)],
  ["BigInt", "asIntN", () => BigInt.asIntN(8, 1n)],
  ["Object", "fromEntries", () => Object.fromEntries([])],
];
for (const [holder, member, call] of calls) {
  const o: any = g[key(holder)];
  const own = o[member];
  const before = call();
  o[key(member)] = answer;
  const during = call();
  o[key(member)] = own;
  console.log(holder, member, before === "replaced", during === "replaced", call() === "replaced");
}
