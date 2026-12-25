exports.call = (x) => ["first", x];
exports.box = { v: 1, m(x) { return [this.v, x]; } };
exports.Made = class { constructor(x) { this.tag = ["first", x]; } static make(x) { return ["first", x]; } };
exports.change = () => {
  exports.call = (x) => ["later", x];
  exports.box = { v: 2, m(x) { return [this.v, x]; } };
  exports.Made = class { constructor(x) { this.tag = ["later", x]; } static make(x) { return ["later", x]; } };
  return "arg";
};
