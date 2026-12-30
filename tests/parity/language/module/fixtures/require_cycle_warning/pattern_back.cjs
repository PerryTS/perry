const { y, x, z: { deep } = { deep: 5 }, ...rest } = require("./pattern_lib.cjs");
exports.seen = [y, x, deep, rest];
