// module.exports = Real;
/*
module.exports = Real;
exports.commented = 1;
*/
const text = `
const seen = require('./seen.cjs');
class Other { }
exports.phantom = 1;
module.exports = class { m() { return "}" } };
`;
const seen = require('./seen.cjs');
class Real { m() { return seen.one } }
exports.Real = Real;
exports.make = () => [text, new Real().m()];
