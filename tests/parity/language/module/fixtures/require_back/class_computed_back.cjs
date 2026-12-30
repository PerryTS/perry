const Lib = require("./class_computed_lib.cjs");
exports.early = typeof Lib + ":" + Lib.name + ":" + Lib.kind + ":" + new Lib(1).hi();
exports.late = () => Lib.name + ":" + Lib.kind + ":" + new Lib(2).hi();
exports.lib = () => Lib;
exports.Sub = class Sub extends Lib {
  hi() { return "sub " + super.hi(); }
};
