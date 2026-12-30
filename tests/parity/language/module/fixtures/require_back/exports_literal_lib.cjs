exports.before = "set";
require("./exports_literal_back.cjs");
exports.x = "old";
module.exports = { x: "new", late: true };
