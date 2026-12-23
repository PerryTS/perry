// With an object validator that does not match, an Error given as the message
// is what `throws` and `rejects` throw. A `null` message given to `match` or
// `doesNotMatch` counts as given for `generatedMessage`.
import assert from "node:assert";

const own = new RangeError("own");
const boom = () => { throw new Error("boom"); };
const reject = async () => { throw new Error("boom"); };

try {
  assert.throws(boom, { message: "other" }, own);
} catch (e: any) {
  console.log("throws, own error:", e === own);
}
try {
  await assert.rejects(reject, { message: "other" }, own);
} catch (e: any) {
  console.log("rejects, own error:", e === own);
}
try {
  assert.match("a", /b/, null as any);
} catch (e: any) {
  console.log("match, null message:", e.code, e.generatedMessage);
}
try {
  assert.doesNotMatch("a", /a/, null as any);
} catch (e: any) {
  console.log("doesNotMatch, null message:", e.code, e.generatedMessage);
}
