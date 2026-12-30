const lib = require("./plain_lib.cjs");
exports.seen = [lib.y, lib.x, lib["a"], (() => lib.now)()];
exports.later = () => lib.later;
exports.asked = ["in" in lib, Object.getOwnPropertyDescriptor(lib, "own"), lib.hasOwnProperty("has"), typeof lib.toString, lib.__esModule];
lib.stored = 4;
exports.stored = lib.stored;
delete lib.deleted;
