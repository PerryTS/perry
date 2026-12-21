// @ts-nocheck
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var n = 0;
var require_t = __commonJS(function(exports) {
  if (n++ === 0) throw new Error("first");
  exports.f = function f() { console.log("complete"); };
});
try { require_t(); } catch { console.log("caught"); }
var { f } = require_t();
try { f(); } catch { console.log("partial"); }
export default 0;
