'use strict';
// R-CJS-FLAT TDZ: b calls f during its init, before LATE is initialized.
exports.f = () => LATE;
const b = require('./tdz_b.cjs');
const LATE = 'late-value';
exports.fromB = b.result;
exports.again = () => exports.f();
