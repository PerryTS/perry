module.exports = { x: "new" };
require("./replaced_back.cjs");
module.exports = class Lib {};
