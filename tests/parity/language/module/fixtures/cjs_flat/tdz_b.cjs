'use strict';
const a = require('./tdz_a.cjs');
let result;
try { result = 'read ' + a.f(); } catch (e) { result = e instanceof ReferenceError ? 'threw ReferenceError' : 'threw other'; }
exports.result = result;
