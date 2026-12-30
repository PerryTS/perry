const lib = require("./getter_lib.cjs");
exports.seen = typeof lib + ":" + lib.x + ":" + lib.y;
exports.late = () => lib.x + ":" + lib.y;
