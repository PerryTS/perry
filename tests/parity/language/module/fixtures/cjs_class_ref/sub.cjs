'use strict';
const { Base } = require('./base.cjs');
class D extends Base {
  constructor(a) { super(a, a * 2); this.d = true; }
  m() { return 'D.m>' + super.m(); }
}
exports.D = D;
