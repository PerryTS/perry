// process.allowedNodeEnvironmentFlags.has() normalizes its key the way Node
// does: underscores read as dashes, a key with a leading dash is looked up as
// given (less a trailing `=value`), and a key without one names the flag by
// its bare name.
const flags = process.allowedNodeEnvironmentFlags;
const keys = [
  "inspect", "--inspect", "-inspect", "inspect_brk", "--inspect_brk", "--inspect-brk",
  "inspect-brk", "-r", "r", "--require", "require", "-require", "_r", "__inspect",
  "--max-old-space-size", "max_old_space_size", "--max_old_space_size=100", "--inspect=9229",
  "--inspect=", "inspect=1", "-r=x", "--no-warnings", "no-warnings", "warnings",
  "--trace_warnings", "trace-warnings", "-C", "C", "c", "--conditions", "conditions",
  "--no-no-warnings", "--NO-WARNINGS", "--Inspect", "INSPECT", "",
  "-", "--", "--_inspect", "-_r", "--bogus", "bogus", "--this-flag-does-not-exist",
  "-p", "--print", "-e", "--eval", "--v8-options",
];
for (const key of keys) {
  console.log(JSON.stringify(key), flags.has(key));
}
// A key that is not a string is never a member.
const odd: any[] = [1, undefined, null, {}, ["inspect"], Symbol.iterator, new String("inspect")];
for (const key of odd) {
  console.log(typeof key, flags.has(key));
}
// The ordinary Set operations stay the ordinary ones.
console.log(flags instanceof Set, flags.size > 0, [...flags].includes("--inspect"));
// A receiver that is not the flag set: Node reads the list from the receiver's
// private store, so a key with a leading dash throws and a bare key is
// answered from the list Node keeps beside it.
function probe(label: string, fn: () => unknown): void {
  try {
    console.log(label, String(fn()));
  } catch (e) {
    console.log(label, "THROW", (e as Error).constructor.name, (e as Error).message);
  }
}
const has: any = flags.has;
class Mine extends Set<string> {}
const receivers: [string, any][] = [
  ["{}", {}], ["undefined", undefined], ["null", null], ["1", 1], ["str", "abc"], ["[]", []],
  ["fn", function () {}], ["Set", new Set(["--inspect"])], ["Map", new Map()],
  ["subclass", new Mine(["--inspect"])], ["Object.create(flags)", Object.create(flags)],
  ["Object.create(Object.create(flags))", Object.create(Object.create(flags))],
];
for (const [name, receiver] of receivers) {
  for (const key of ["--inspect", "-r", "inspect", "r", "nope", "--nope", 5]) {
    probe(name + " " + String(key), () => has.call(receiver, key));
  }
}
probe("Object.create(flags).has", () => Object.create(flags).has("--inspect"));
// The members of a Set passed through call are never read; many of them, and
// a collection while the call runs, change nothing.
let thrown = 0;
let found = 0;
for (let i = 0; i < 300; i++) {
  const members = new Set<string>();
  for (let j = 0; j < 20; j++) members.add("--inspect" + String(i) + "-" + String(j));
  try {
    has.call(members, "--inspect");
  } catch (e) {
    if (e instanceof TypeError) thrown++;
  }
  if (has.call(Object.create(flags), "inspect_brk")) found++;
}
console.log("loop", thrown, found);
