// `assert.throws` / `assert.rejects`: a string second argument is the failure
// message, and an arrow validator (no `prototype`) is called, never used as the
// right-hand side of `instanceof`.
// An object validator compares every own key, including fields an Error
// subclass sets (`{ status: 503 }`).
import assert from "node:assert/strict";
import loose from "node:assert";
function check(label: string, fn: () => void): void {
  try { fn(); console.log(label, "ok"); } catch (e: any) { console.log(label, "threw", e.name, "with the label:", e.message.includes("label")); }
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
const own = new RangeError("from the validator");
const throwsOwn = () => { throw own; };
const isOwn = (label: string, fn: () => void) => { try { fn(); console.log(label, "ok"); } catch (e) { console.log(label, "own error:", e === own); } };
isOwn("validator throws           ", () => assert.throws(boom, throwsOwn));
isOwn("validator throws, no throw ", () => assert.doesNotThrow(boom, throwsOwn));
class Hooked { static [Symbol.hasInstance](): boolean { throw own; } }
isOwn("instance check throws      ", () => assert.throws(boom, Hooked));
code("other throw passes through ", () => assert.doesNotThrow(boom, TypeError));
code("object matcher, no throw   ", () => assert.doesNotThrow(boom, { message: "other" } as any));
code("regexp matcher, no throw   ", () => assert.doesNotThrow(boom, /other/));
code("falsy matcher, no throw    ", () => assert.doesNotThrow(boom, 0 as any));
code("falsy matcher              ", () => assert.throws(boom, 0 as any));
code("named like the class       ", () => assert.throws(() => { throw { name: "TypeError" }; }, TypeError));
// `generatedMessage` is true when the program gave no message for a mismatch, and
// false for a missing or an unwanted throw, whose message always counts as given.
function generated(label: string, fn: () => unknown): void {
  try { fn(); console.log(label, "ok"); } catch (e: any) { console.log(label, e.name, e.code, e.generatedMessage); }
}
const matchers: [string, any][] = [
  ["class", TypeError], ["regexp", /other/], ["object", { message: "other" }], ["error", new Error("other")], ["arrow", () => false],
];
for (const [kind, matcher] of matchers) {
  generated(`${kind}, no message   `, () => assert.throws(boom, matcher));
  generated(`${kind}, message      `, () => assert.throws(boom, matcher, "why"));
  generated(`${kind}, empty message`, () => assert.throws(boom, matcher, ""));
  generated(`${kind}, no throw     `, () => assert.throws(() => {}, matcher));
}
generated("thrown primitive, object ", () => assert.throws(() => { throw 5; }, { a: 1 }));
generated("no throw                 ", () => assert.throws(() => {}));
generated("no throw, label          ", () => assert.throws(() => {}, "why"));
generated("unwanted throw           ", () => assert.doesNotThrow(boom));
generated("unwanted throw, label    ", () => assert.doesNotThrow(boom, "why"));
generated("unwanted throw, class    ", () => assert.doesNotThrow(boom, Error));
const operators: [string, (...message: string[]) => void][] = [
  ["ok", (...m) => loose.ok(0, ...m)],
  ["fail", (...m) => loose.fail(...m)],
  ["equal", (...m) => loose.equal(1, 2, ...m)],
  ["notEqual", (...m) => loose.notEqual(1, 1, ...m)],
  ["strictEqual", (...m) => loose.strictEqual(1, 2, ...m)],
  ["notStrictEqual", (...m) => loose.notStrictEqual(1, 1, ...m)],
  ["deepEqual", (...m) => loose.deepEqual([1], [2], ...m)],
  ["notDeepEqual", (...m) => loose.notDeepEqual([1], [1], ...m)],
  ["deepStrictEqual", (...m) => loose.deepStrictEqual([1], [2], ...m)],
  ["notDeepStrictEqual", (...m) => loose.notDeepStrictEqual([1], [1], ...m)],
  ["partialDeepStrictEqual", (...m) => loose.partialDeepStrictEqual({ a: 1 }, { a: 2 }, ...m)],
  ["match", (...m) => loose.match("abc", /x/, ...m)],
  ["match, no string", (...m) => loose.match(5 as any, /x/, ...m)],
  ["doesNotMatch", (...m) => loose.doesNotMatch("abc", /a/, ...m)],
  ["AssertionError", (...m) => { throw new assert.AssertionError({ actual: 1, expected: 2, operator: "x", message: m[0] }); }],
];
for (const [name, run] of operators) {
  generated(`${name}, no message   `, () => run());
  generated(`${name}, message      `, () => run("why"));
  generated(`${name}, empty message`, () => run(""));
}
generated("ifError", () => assert.ifError(new Error("x")));
// Every value of type object is a property matcher; one without own enumerable keys is refused.
const thrower = (value: unknown) => () => { throw value; };
const validators: [string, any, any][] = [
  ["array", { 0: "a" }, ["a"]], ["array, other", { 0: "b" }, ["a"]], ["array, regexp", ["abc"], [/b/]], ["array, empty", {}, []],
  ["map", {}, new Map([[1, 2]])], ["map, own key", { x: 1 }, Object.assign(new Map(), { x: 1 })], ["map, other key", { x: 2 }, Object.assign(new Map(), { x: 1 })],
  ["set", {}, new Set([1])], ["date", {}, new Date(0)], ["date, own key", { x: 1 }, Object.assign(new Date(0), { x: 1 })],
  ["typed array", { 0: 7 }, new Uint8Array([7])], ["typed array, other", { 0: 8 }, new Uint8Array([7])], ["typed array, empty", {}, new Uint8Array(0)],
  ["proxy", { x: 1 }, new Proxy({ x: 1 }, {})], ["proxy, other", { x: 2 }, new Proxy({ x: 1 }, {})], ["proxy, empty", {}, new Proxy({}, {})],
  ["thrown proxy", new Proxy({ x: 1 }, {}), { x: 1 }], ["thrown map", new Map(), { size: 0 }], ["thrown array", [1, 2], { length: 2 }],
  ["thrown typed array", new Uint8Array(3), { length: 3 }], ["thrown function", () => 1, { length: 0 }], ["thrown date", new Date(0), { x: undefined }],
];
for (const [kind, value, validator] of validators) generated(`validator ${kind}`, () => assert.throws(thrower(value), validator));
// The reads of a validator: the string against the RegExp, then the presence of the key, then the values.
const logged = (name: string, object: any, log: string[]) => new Proxy(object, {
  get(target, key) { log.push(`${name}.${String(key)}`); return Reflect.get(target, key); },
  has(target, key) { log.push(`${String(key)} in ${name}`); return Reflect.has(target, key); },
});
const compared: [any, any][] = [
  [{ s: 1 }, { s: 1 }], [{ s: "x" }, { s: "x" }], [{ s: "x" }, { s: /x/ }], [{ s: "x" }, { s: /y/ }], [{}, { s: undefined }],
  [{ s: 1, m: "k" }, { s: 1, m: /k/ }], [{ s: 1, m: "k" }, { s: 2, m: /k/ }],
];
for (const [value, validator] of compared) {
  const log: string[] = [];
  generated("reads", () => assert.throws(thrower(logged("thrown", value, log)), logged("validator", validator, log), "why"));
  console.log(log.join(" | "));
}
const edited = { status: 0 };
generated("getter edits the thrown object", () => assert.throws(thrower(edited), { get status() { edited.status = 1; return 1; } }));
const getter = () => ({ get status(): number { throw new RangeError("read"); } });
generated("absent key, message   ", () => assert.throws(thrower({}), getter(), "why"));
generated("absent key, no message", () => assert.throws(thrower({}), getter()));
// A label takes no message argument after it, `null` included.
generated("label, message     ", () => assert.throws(boom, "label", "why"));
generated("label, null        ", () => assert.throws(boom, "label", null as any));
generated("label, null, unwanted", () => assert.doesNotThrow(boom, "label", null as any));
generated("class, null        ", () => assert.throws(boom, TypeError, null as any));
// A bound class inherits `prototype` from the class it extends.
class Plain { x = 1; }
const bounds: [string, any, any][] = [["error class", Custom, new Custom("c")], ["Error", Error, new Custom("c")], ["TypeError", TypeError, new TypeError("t")], ["class", Plain, new Plain()], ["Object", Object, {}]];
for (const [kind, constructor, value] of bounds) {
  generated(`bound ${kind}, throws`, () => assert.throws(thrower(value), constructor.bind(null)));
  generated(`bound ${kind}, doesNotThrow`, () => assert.doesNotThrow(thrower(value), constructor.bind(null)));
}
// Every assertion by kind of message: what is thrown, whether the message is what was given, and the flag.
const given = new RangeError("given");
const messages: [string, any][] = [
  ["string", "why"], ["empty string", ""], ["null", null], ["undefined", undefined], ["number", 5], ["zero", 0], ["object", { a: 1 }], ["Error", given],
  ["factory", (actual: unknown, wanted: unknown) => `made of ${typeof actual} and ${typeof wanted}`], ["factory, no string", () => 1], ["factory, throws", () => { throw given; }],
];
const outcome = (e: any): string =>
  e === given ? "the given error" : [e.name, e.code, e.generatedMessage, e.operator, /^(why|made of .*|)$/.test(e.message.split("\n")[0]) ? JSON.stringify(e.message.split("\n")[0]) : "other text"].join(" ");
const refused = (e: any): string => e.code === "ERR_INVALID_ARG_TYPE" ? e.message : "";
const comparisons: [string, any[]][] = [
  ["equal", [1, 2]], ["notEqual", [1, 1]], ["strictEqual", [1, 2]], ["notStrictEqual", [1, 1]], ["deepEqual", [[1], [2]]], ["notDeepEqual", [[1], [1]]],
  ["deepStrictEqual", [[1], [2]]], ["notDeepStrictEqual", [[1], [1]]], ["partialDeepStrictEqual", [{ a: 1 }, { a: 2 }]],
  ["match", ["abc", /x/]], ["match", [5, /x/]], ["doesNotMatch", ["abc", /a/]], ["ok", [0]], ["fail", []],
  ["throws", [boom, TypeError]], ["throws", [boom, /other/]], ["throws", [boom, { message: "other" }]], ["throws", [boom, new Error("other")]], ["throws", [boom, () => false]],
  ["throws", [() => { throw 5; }, { a: 1 }]], ["throws", [() => {}, TypeError]], ["doesNotThrow", [boom, Error]], ["doesNotThrow", [boom, TypeError]],
];
// Node adds a diff to the given text of these, and its own text to an empty one; Perry has only the given text.
const diffed = ["equal", "deepEqual", "strictEqual", "deepStrictEqual", "partialDeepStrictEqual"];
const surfaces: [string, any][] = [
  ["assert", loose], ["strict", assert], ["Assert", new loose.Assert({ strict: false })], ["strict Assert", new loose.Assert()],
];
for (const [surface, methods] of surfaces) {
  for (const [name, operands] of comparisons) {
    for (const [kind, message] of messages) {
      // Node tells an explicit `undefined` from no message by the argument count, which Perry does not pass on.
      if (kind === "undefined" && /equal|match/i.test(name)) continue;
      if (kind === "empty string" && diffed.includes(name)) continue;
      try { methods[name](...operands, message); console.log(surface, name, kind, "ok"); } catch (e) { console.log(surface, name, kind, "|", outcome(e), refused(e)); }
    }
  }
}
for (const message of [undefined, null, "", "why", 5, given]) {
  try { loose.fail(message as any); } catch (e: any) { console.log("fail", String(message), e === given, e.message, e.generatedMessage); }
}
// The texts of a missing and of an unwanted throw.
const text = (label: string, fn: () => unknown): void => { try { fn(); console.log(label, "ok"); } catch (e: any) { console.log(label, JSON.stringify(e.message), typeof e.expected === "function" ? e.expected.name : e.expected, e.generatedMessage); } };
const missing: [string, any[]][] = [
  ["nothing", []], ["label", ["label"]], ["class", [TypeError]], ["class, label", [TypeError, "label"]], ["class, error", [Custom, given]], ["null", [null]], ["null, label", [null, "label"]],
  ["object", [{ a: 1 }]], ["named object", [{ name: "N" }, "label"]], ["empty name", [{ name: "" }, "label"]], ["regexp", [/x/, "label"]], ["empty label", [""]], ["number label", [TypeError, 5]],
];
for (const [kind, rest] of missing) text(`missing, ${kind}`, () => (loose as any).throws(() => {}, ...rest));
const unwanted: [string, any[]][] = [["nothing", []], ["label", ["label"]], ["class", [Error]], ["class, label", [Error, "label"]], ["null", [null]], ["zero", [0]], ["class, error", [Error, given]], ["empty label", [""]]];
for (const [kind, rest] of unwanted) text(`unwanted, ${kind}`, () => (loose as any).doesNotThrow(boom, ...rest));
for (const value of [5, "text", null, undefined, {}, { message: 7 }]) text("unwanted value", () => assert.doesNotThrow(thrower(value)));
// A validator function runs with a fresh empty object as `this`.
text("validator this", () => assert.throws(boom, function (this: any) { return typeof this === "object" && this !== globalThis && Object.keys(this).length === 0; }));
// Keys and labels are compared as JS strings, lone surrogates included.
text("surrogate key", () => assert.throws(thrower({ "\ud800": 1 }), { "\ud800": 1 }));
text("surrogate key, other", () => assert.throws(thrower({ "\ud800": 1, "\udc00": 2 }), { "\udc00": 2 }));
generated("surrogate label", () => assert.throws(thrower(new Error("\ud800")), "\udc00"));
generated("surrogate label, same", () => assert.throws(thrower(new Error("\ud800")), "\ud800"));
async function main(): Promise<void> {
  await assert.rejects(async () => { throw new Custom("c"); }, (e: unknown) => e instanceof Custom).then(() => console.log("rejects arrow    ok"));
  await assert.rejects(async () => { throw new Error("c"); }, "label").then(() => console.log("rejects string   ok"));
  const reject = async () => { throw new WithStatus("c", 503); };
  const settles = (label: string, promise: Promise<void>) =>
    promise.then(() => console.log(label, "ok"), (e: any) => console.log(label, e.name, e.code, "own error:", e === own, "label:", String(e.message).includes("label")));
  await settles("rejects, validator throws      ", assert.rejects(reject, throwsOwn));
  await settles("rejects, getter throws         ", assert.rejects(reject, { get status(): number { throw new RangeError("g"); } }));
  await settles("rejects, label is the message  ", assert.rejects(reject, "c"));
  await settles("rejects, synchronous throw     ", assert.rejects((() => { throw new WithStatus("c", 503); }) as any, { status: 503 }));
  await settles("rejects, fulfilled             ", assert.rejects(async () => {}, "label"));
  await settles("doesNotReject, other class     ", assert.doesNotReject(reject, TypeError));
  await settles("doesNotReject, validator throws", assert.doesNotReject(reject, throwsOwn));
  const flagged = (label: string, promise: Promise<void>) =>
    promise.then(() => console.log(label, "ok"), (e: any) => console.log(label, e.name, e.code, e.generatedMessage));
  await flagged("rejects, class                 ", assert.rejects(reject, TypeError));
  await flagged("rejects, class and message     ", assert.rejects(reject, TypeError, "why"));
  await flagged("rejects, fulfilled             ", assert.rejects(async () => {}));
  await flagged("rejects, label and null        ", assert.rejects(reject, "label", null as any));
  await flagged("doesNotReject                  ", assert.doesNotReject(reject));
  // An object with callable `then` and `catch` is a promise to these assertions.
  const rejecting = { then(_: unknown, no: (e: Error) => void) { no(new Error("t")); }, catch() {} } as any;
  const fulfilling = { then(yes: (v: number) => void) { yes(1); }, catch() {} } as any;
  class Thenable { then(_: unknown, no: (e: Error) => void) { no(new Error("t")); } catch() {} }
  const others: [string, any][] = [
    ["rejecting", rejecting], ["fulfilling", fulfilling], ["class", new Thenable()],
    ["inherited", Object.create(rejecting)], ["proxy", new Proxy(rejecting, {})],
    ["then throws", { then() { throw new Error("t"); }, catch() {} }],
    ["then getter throws", { get then() { throw new RangeError("g"); }, catch() {} }],
    ["no catch", { then() {} }], ["catch is no function", { then() {}, catch: 1 }],
    ["function", Object.assign(() => 1, rejecting)], ["null", null], ["array", []],
    ["promise subclass", (class extends Promise<never> {}).reject(new Error("t"))],
  ];
  for (const [kind, value] of others) {
    await flagged(`rejects ${kind}`, assert.rejects(value, /t/));
    await flagged(`rejects () => ${kind}`, assert.rejects(() => value, /t/));
    await flagged(`doesNotReject ${kind}`, assert.doesNotReject(value));
    await flagged(`doesNotReject () => ${kind}`, assert.doesNotReject(() => value));
  }
  const settled = async (label: string, promise: Promise<void>) => {
    try { await promise; console.log(label, "ok"); } catch (e: any) { console.log(label, "|", e === given ? "the given error" : JSON.stringify(e.message), e.code, e.generatedMessage); }
  };
  for (const [kind, rest] of missing) await settled(`missing rejection, ${kind}`, (loose as any).rejects(async () => {}, ...rest));
  for (const [kind, rest] of unwanted) await settled(`unwanted rejection, ${kind}`, (loose as any).doesNotReject(async () => { throw new Error("boom"); }, ...rest));
  for (const [kind, message] of messages) {
    for (const matcher of [{ message: "other" }, TypeError]) {
      try { await (assert as any).rejects(reject, matcher, message); } catch (e) { console.log("rejects", typeof matcher, kind, "|", outcome(e), refused(e)); }
    }
  }
}
main();
