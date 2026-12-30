const lib = require("./rerun_same_lib.cjs");
exports.seen = typeof lib + ":" + lib.run;
exports.lib = () => lib;
