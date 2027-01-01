const { look } = require('../../plain-object-test-exports.cjs');
const a = require('./a.cjs');
look('a, unfinished', a);
exports.first = a.first;
exports.last = 2;
