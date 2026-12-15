'use strict';
const b = require('./cyc_b.cjs');
class K { constructor() { this.k = 'K'; } }
exports.K = K;
exports.fromB = b.early;
exports.late = () => b.late();
