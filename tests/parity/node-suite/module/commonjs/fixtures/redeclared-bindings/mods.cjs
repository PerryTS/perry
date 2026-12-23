var module = typeof module !== "undefined" ? module : "fallback";
var exports = typeof exports !== "undefined" ? exports : "fallback";
var require = typeof require !== "undefined" ? require : "fallback";
exports.kinds = [typeof module, typeof exports, typeof require, module.exports === exports, typeof require("path").join];
console.log(exports.kinds);
