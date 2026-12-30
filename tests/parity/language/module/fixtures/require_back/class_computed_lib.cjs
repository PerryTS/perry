module.exports = class First {
  constructor(n) { this.n = n; }
  hi() { return "first " + this.n; }
};
require([".", "class_computed_back.cjs"].join("/"));
module.exports.kind = "first";
module.exports = class Second {
  constructor(n) { this.n = n; }
  hi() { return "second " + this.n; }
};
module.exports.kind = "second";
