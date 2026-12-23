'use strict';
const a = require('./cyc_a.cjs');
exports.seen = JSON.stringify(Object.keys(a)) + ':' + a.early;
exports.later = () => ('A' in a ? 'replaced' : 'partial') + ':' + Object.keys(a).join('|');
