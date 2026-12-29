import assert from "node:assert";
import strict, { equal, ok } from "node:assert/strict";
import * as namespace from "node:assert/strict";

// A spread in a call of a strict method gives its elements, not an array.
function report(label: string, call: () => void) {
  try {
    call();
    console.log(label, "passed");
  } catch (e: any) {
    console.log(label, e.name, e.code, e.generatedMessage, e.message.split("\n")[0]);
  }
}
const none: any[] = [];

report("default import", () => strict.equal(1, 2, ...none));
report("namespace import", () => namespace.equal(1, 2, ...none));
report("named import", () => equal(1, 2, ...none));
report("assert.strict", () => assert.strict.equal(1, 2, ...none));
report("message", () => strict.equal(1, 2, ...["given"]));
report("all arguments", () => (strict as any).equal(...[1, 2, "all"]));
report("equal values", () => (strict as any).equal(...[1, 1]));
report("deepEqual", () => strict.deepEqual([1], [2], ...["deep"]));
report("notEqual", () => strict.notEqual(1, 1, ...["same"]));
report("match", () => strict.match("a", /b/, ...["no match"]));
report("ok", () => ok(0, ...["not ok"]));
report("strict itself", () => strict(0, ...["falsy"]));
report("throws", () => (strict as any).throws(() => {}, ...none));
