import assert from "node:assert";
import strict from "node:assert/strict";

// An explicit `undefined` is no valid message; only an absent one is generated.
function report(label: string, call: () => void) {
  try {
    call();
    console.log(label, "passed");
  } catch (e: any) {
    const text = e.code === "ERR_ASSERTION" ? "" : e.message;
    console.log(label, e.name, e.code, e.generatedMessage, text);
  }
}
const calls: [string, any, any][] = [
  ["equal", 1, 2],
  ["notEqual", 1, 1],
  ["strictEqual", 1, 2],
  ["notStrictEqual", 1, 1],
  ["deepEqual", [1], [2]],
  ["notDeepEqual", [1], [1]],
  ["deepStrictEqual", [1], [2]],
  ["notDeepStrictEqual", [1], [1]],
  ["partialDeepStrictEqual", { a: 1 }, { a: 2 }],
  ["match", "a", /b/],
  ["doesNotMatch", "a", /a/],
];
for (const [name, a, b] of calls) {
  for (const [kind, module] of [["legacy", assert], ["strict", strict]] as [string, any][]) {
    report(`${kind} ${name} absent`, () => module[name](a, b));
    report(`${kind} ${name} undefined`, () => module[name](a, b, undefined));
  }
}

report("direct absent", () => assert.equal(1, 2));
report("direct undefined", () => assert.equal(1, 2, undefined));
report("direct strict undefined", () => strict.deepEqual([1], [2], undefined));
report("direct match undefined", () => assert.match("a", /b/, undefined));
report("nothing to report", () => assert.equal(1, 1, undefined));
report("ok undefined", () => assert.ok(0, undefined));
report("throws undefined", () => assert.throws(() => {}, undefined, undefined));

const equal: any = assert.equal;
report("value absent", () => equal(1, 2));
report("value undefined", () => equal(1, 2, undefined));
report("call absent", () => equal.call(null, 1, 2));
report("apply undefined", () => equal.apply(null, [1, 2, undefined]));
const { strictEqual } = assert;
report("destructured absent", () => strictEqual(1, 2));
report("destructured undefined", () => strictEqual(1, 2, undefined));
const instance = new assert.Assert();
report("instance absent", () => instance.equal(1, 2));
report("instance undefined", () => instance.equal(1, 2, undefined));
