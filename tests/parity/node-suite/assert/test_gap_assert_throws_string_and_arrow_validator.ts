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
const boom = () => { throw new Error("boom"); };
function code(label: string, fn: () => void): void {
  try { fn(); console.log(label, "ok"); } catch (e: any) { console.log(label, e.name, e.code); }
}
code("label is the thrown message", () => assert.throws(boom, "boom"));
code("label is the thrown string ", () => assert.throws(() => { throw "boom"; }, "boom"));
code("primitive matcher          ", () => assert.throws(boom, 5 as any));
code("primitive matcher, no throw", () => assert.doesNotThrow(boom, 5 as any));
code("empty validator            ", () => assert.throws(boom, {}));
const withStatus = () => { throw new WithStatus("s", 503); };
code("null key                   ", () => assert.throws(withStatus, { status: 503, code: null } as any));
code("undefined key, absent      ", () => assert.throws(withStatus, { status: 503, code: undefined }));
code("undefined key, present     ", () => assert.throws(() => { throw { status: 1, code: undefined }; }, { code: undefined }));
code("loosely equal key          ", () => assert.throws(withStatus, { status: "503" }));
code("deeply equal key           ", () => assert.throws(() => { throw { list: [1, { a: 2 }] }; }, { list: [1, { a: 2 }] }));
code("error validator            ", () => assert.throws(boom, new Error("boom")));
code("other error validator      ", () => assert.throws(boom, new Error("other")));
code("other error class          ", () => assert.throws(boom, Custom));
code("other builtin error class  ", () => assert.throws(boom, TypeError));
code("validator throws           ", () => assert.throws(boom, () => { throw new RangeError("from the validator"); }));
class Hooked { static [Symbol.hasInstance](): boolean { throw new RangeError("from the hook"); } }
code("instance check throws      ", () => assert.throws(boom, Hooked));
code("other throw passes through ", () => assert.doesNotThrow(boom, TypeError));
code("object matcher, no throw   ", () => assert.doesNotThrow(boom, { message: "other" } as any));
code("regexp matcher, no throw   ", () => assert.doesNotThrow(boom, /other/));
code("falsy matcher, no throw    ", () => assert.doesNotThrow(boom, 0 as any));
code("falsy matcher              ", () => assert.throws(boom, 0 as any));
code("named like the class       ", () => assert.throws(() => { throw { name: "TypeError" }; }, TypeError));
async function main(): Promise<void> {
  await assert.rejects(async () => { throw new Custom("c"); }, (e: unknown) => e instanceof Custom).then(() => console.log("rejects arrow    ok"));
  await assert.rejects(async () => { throw new Error("c"); }, "label").then(() => console.log("rejects string   ok"));
  const reject = async () => { throw new WithStatus("c", 503); };
  const settles = (label: string, promise: Promise<void>) =>
    promise.then(() => console.log(label, "ok"), (e: any) => console.log(label, e.name, e.code));
  await settles("rejects, validator throws      ", assert.rejects(reject, () => { throw new RangeError("v"); }));
  await settles("rejects, getter throws         ", assert.rejects(reject, { get status(): number { throw new RangeError("g"); } }));
  await settles("rejects, label is the message  ", assert.rejects(reject, "c"));
  await settles("rejects, synchronous throw     ", assert.rejects((() => { throw new WithStatus("c", 503); }) as any, { status: 503 }));
  await settles("rejects, fulfilled             ", assert.rejects(async () => {}, "label"));
  await settles("doesNotReject, other class     ", assert.doesNotReject(reject, TypeError));
  await settles("doesNotReject, validator throws", assert.doesNotReject(reject, () => { throw new RangeError("v"); }));
}
main();
