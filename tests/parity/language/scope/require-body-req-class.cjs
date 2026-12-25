// A class with the name that the compiler gives to its import is no second
// declaration of it.
class _req_0 { name() { return "mine 0"; } }
class _lazyreq_1 { name() { return "mine 1"; } }
const util = typeof require("util");
const later = () => typeof require("path");
console.log(util, later(), new _req_0().name(), new _lazyreq_1().name());
