// The `exports` object of a CommonJS module is an ordinary object: printed without a class name, deeply equal to a literal.
import assert from "node:assert";
import util from "node:util";
import plain from "./fixtures/plain-exports/plain.cjs";
import report from "./fixtures/plain-exports/report.cjs";
console.log(plain, [plain], { plain });
console.log(util.inspect(plain), util.format("%o %O", plain, plain));
assert.deepStrictEqual(plain, { list: [1], choice: "x", nested: { a: 1 } });
assert.deepStrictEqual({ list: [1], choice: "x", nested: { a: 1 } }, plain);
console.log(util.isDeepStrictEqual(plain, { list: [1], choice: "x", nested: { a: 1 } }), util.isDeepStrictEqual(plain, { list: [1] }));
class Named { list = [1]; choice = "x"; nested = { a: 1 }; }
console.log(util.isDeepStrictEqual(plain, new Named()), new Named());
console.log((report as any).lines.join("\n"));
