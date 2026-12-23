const util = require("node:util");
exports.a = 1;
exports.b = "two";
const before = util.inspect(exports);
const prototype = Object.getPrototypeOf(exports) === Object.prototype;
const cache = util.inspect(require.cache, { depth: 0 }).startsWith("[Object: null prototype]");
let thrown = "";
try { require("node:assert").deepStrictEqual(exports, { a: 2, b: "two" }); } catch (error) { thrown = error.code; }
exports.lines = [before, prototype, exports.constructor.name, cache, thrown];
