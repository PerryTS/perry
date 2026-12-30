import test from "node:test";

// A string in place of the matcher is the message of `t.assert.throws` and its
// family, unless the thrown error says the same.
const boom = () => {
  throw new Error("boom");
};
const calls: [string, (t: any) => any][] = [
  ["throws label", (t) => t.assert.throws(boom, "should throw")],
  ["throws nothing", (t) => t.assert.throws(() => {}, "should throw")],
  ["throws ambiguous", (t) => t.assert.throws(boom, "boom")],
  ["throws ambiguous value", (t) => t.assert.throws(() => { throw "boom"; }, "boom")],
  ["throws label and message", (t) => t.assert.throws(boom, "should throw", "given")],
  ["throws alone", (t) => t.assert.throws(boom)],
  ["throws nothing alone", (t) => t.assert.throws(() => {})],
  ["throws matcher", (t) => t.assert.throws(boom, /other/)],
  ["throws matcher and message", (t) => t.assert.throws(boom, /other/, "given")],
  ["rejects label", (t) => t.assert.rejects(async () => boom(), "should reject")],
  ["rejects nothing", (t) => t.assert.rejects(async () => {}, "should reject")],
  ["rejects ambiguous", (t) => t.assert.rejects(async () => boom(), "boom")],
  ["rejects alone", (t) => t.assert.rejects(async () => {})],
  ["doesNotThrow label", (t) => t.assert.doesNotThrow(boom, "should not throw")],
  ["doesNotThrow alone", (t) => t.assert.doesNotThrow(boom)],
  ["doesNotReject label", (t) => t.assert.doesNotReject(async () => boom(), "should not reject")],
  ["doesNotReject alone", (t) => t.assert.doesNotReject(async () => boom())],
  ["equal alone", (t) => t.assert.equal(1, 2)],
];
// Their default texts are not about the second argument.
const codeOnly = ["throws matcher", "equal alone"];
test("labels", async (t) => {
  for (const [label, call] of calls) {
    try {
      await call(t);
      console.log(label, "passed");
    } catch (e: any) {
      console.log(label, e.name, e.code, e.generatedMessage, codeOnly.includes(label) ? "" : JSON.stringify(e.message));
    }
  }
});
