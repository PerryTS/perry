console.log(typeof __dirname, typeof __filename, typeof module, typeof exports, typeof require);
const before = __dirname;
if (true) { var __dirname = __dirname || "x"; }
{ var __filename; var module; var exports; var require; }
console.log(__dirname === before, typeof __filename, typeof module, typeof exports, typeof require);
function f() { return __dirname === before; }
console.log(f());
__dirname = "changed";
console.log(f(), __dirname);
exports.x = 1;
console.log(require("path").basename(__filename), module.exports.x);
