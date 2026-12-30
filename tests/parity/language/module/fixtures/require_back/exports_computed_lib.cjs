exports.before = "set";
require([".", "exports_computed_back.cjs"].join("/"));
exports.x = "old";
module.exports = { x: "new", late: true };
