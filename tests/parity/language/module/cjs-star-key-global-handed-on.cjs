// A program that stores under the key "*" and hands the global object on may
// replace any builtin as far as the compiler can tell. The names the compiler
// itself writes into the generated CommonJS modules are not among them: the
// program starts, and a builtin that is really replaced is the replacement.
const handlers = {};
handlers["*"] = "any";

function install(target) {
  const real = target.parseInt;
  target.parseInt = (text) => real(text) + 1;
  const from = target.Buffer.from;
  target.Buffer.from = (value, ...rest) => from(value === "a" ? "a!" : value, ...rest);
  // Perry gives this name a meaning of its own; here it is the program's.
  target.fetchWithAuth = (url, auth) => `mine ${url} ${auth}`;
}
install(globalThis);

const path = require("node:path");
const self = require("./cjs-star-key-global-handed-on.cjs");
exports.name = path.basename(__filename);

console.log(handlers["*"], self === module.exports, exports.name);
console.log(require.cache[__filename] === module, require.main === module);
console.log(parseInt("41"), Buffer.from("a").toString(), isNaN(Number("x")));
console.log(fetchWithAuth("u", "a"));
try {
  require("./no-such-" + path.sep.length);
} catch (e) {
  console.log(e.code);
}
