// A `require` of a module that is not installed throws MODULE_NOT_FOUND when
// the call runs, inside a `try` or not (Node). Perry used to hand back a stand-in
// `true` for a call outside a lexical `try`.
function load() {
  return require("perry-parity-not-installed-unres1");
}
try {
  const value = load();
  console.log("loaded", typeof value);
} catch (error) {
  console.log("caught", error.code, String(error.message).split("\n")[0]);
}
let optional = null;
try {
  optional = require("perry-parity-optional-unres1");
} catch (error) {
  console.log("optional", error.code);
}
console.log("fallback", optional === null);
