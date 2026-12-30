const lib = require("./rerun_other_lib.cjs");
exports.seen = typeof lib + ":" + lib.value + ":" + lib.first;
exports.lib = () => lib;
