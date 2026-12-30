const lib = require("./exports_computed_lib.cjs");
exports.early = lib.before + ":" + lib.x + ":" + lib.late;
exports.late = () => lib.before + ":" + lib.x + ":" + lib.late;
exports.lib = () => lib;
