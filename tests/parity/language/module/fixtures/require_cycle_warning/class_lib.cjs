module.exports = class Lib { static x = 1; };
require("./class_back.cjs");
module.exports.y = 2;
