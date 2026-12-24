// R-CJS-FLAT: a closed program's entry module is flat too: its own exports
// object and module-scope bindings. Behaviour is Node's.
const dep = require("./fixtures/cjs_flat/som.cjs");
let seen = 0;
function bump() {
  seen += 1;
  return seen;
}
exports.entry = bump() + bump();
console.log(exports.entry, typeof module.exports, Object.keys(module.exports).join(","), typeof dep);
