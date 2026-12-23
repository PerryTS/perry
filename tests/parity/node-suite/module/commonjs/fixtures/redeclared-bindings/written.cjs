console.log(typeof f());
var __dirname = "own", __filename = __dirname + "/file";
function f() { return __dirname; }
exports.paths = [__dirname, __filename];
console.log(exports.paths);
