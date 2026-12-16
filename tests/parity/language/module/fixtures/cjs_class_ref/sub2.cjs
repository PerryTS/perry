'use strict';
const base = require('./base.cjs');
const Orig = base.Base;
base.Base = class Other {
  constructor(a) { this.other = a; }
  m() { return 'Other.m'; }
};
const { Base } = base;
class D2 extends Base {
  constructor(a) { super(a); this.d2 = true; }
  m() { return 'D2>' + super.m(); }
}
base.Base = Orig;
exports.D2 = D2;
exports.Other = Base;
