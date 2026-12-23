var __dirname = typeof __dirname !== "undefined" ? "ok" : "fallback";
var require = typeof require !== "undefined" ? require : null;
console.log(__dirname, typeof require);
exports.done = 1;
if (__dirname) return;
console.log("no");
