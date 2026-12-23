class CjsBase {
  constructor() { this.late = 9; }
  a = 1;
  [Symbol.toStringTag] = "Cjs";
  b = 2;
  sum() { return this.a + this.b + this.late; }
}
module.exports = { CjsBase };
