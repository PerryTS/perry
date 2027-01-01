const { look } = require('../../plain-object-test-exports.cjs');
exports.__esModule = true;
exports.first = 1;
const b = require('./b.cjs');
look('b', b);
exports.last = () => b.last;
