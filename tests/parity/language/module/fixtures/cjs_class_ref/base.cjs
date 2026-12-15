'use strict';
class Base {
  constructor(a, b) { this.a = a; this.b = b; this.nt = new.target.name; }
  m() { return 'Base.m:' + this.a; }
  static s() { return 'Base.s'; }
}
Base.staticField = 41;
exports.Base = Base;
