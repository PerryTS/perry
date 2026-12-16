// `assert.throws` / `assert.rejects`: a string second argument is the failure
// message, and an arrow validator (no `prototype`) is called, never used as the
// right-hand side of `instanceof`. Both threw a TypeError out of the assertion.
// An object validator compares every own key, including fields an Error
// subclass sets (`{ status: 503 }`); only name/message/code/errno were read.
import assert from "node:assert/strict";
function check(label: string, fn: () => void): void {
  try { fn(); console.log(label, "ok"); } catch (e) { console.log(label, "threw", (e as Error).name); }
}
check("string message  ", () => assert.throws(() => { throw new Error("boom"); }, "should throw"));
check("arrow validator ", () => assert.throws(() => { throw new RangeError("r"); }, (e: unknown) => e instanceof RangeError));
check("arrow says false", () => assert.throws(() => { throw new Error("x"); }, () => false));
check("no throw + label", () => assert.throws(() => {}, "label"));
check("doesNotThrow msg", () => assert.doesNotThrow(() => {}, "label"));
class Custom extends Error {}
class WithStatus extends Error { status: number; constructor(m: string, status = 400) { super(m); this.status = status; } }
check("object own field", () => assert.throws(() => { throw new WithStatus("s", 503); }, { status: 503 }));
check("object wrong val", () => assert.throws(() => { throw new WithStatus("s", 503); }, { status: 400 }));
check("object default  ", () => assert.throws(() => { throw new WithStatus("s"); }, { status: 400, message: "s" }));
async function main(): Promise<void> {
  await assert.rejects(async () => { throw new Custom("c"); }, (e: unknown) => e instanceof Custom).then(() => console.log("rejects arrow    ok"));
  await assert.rejects(async () => { throw new Error("c"); }, "label").then(() => console.log("rejects string   ok"));
}
main();
