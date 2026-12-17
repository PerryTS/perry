// Reads its record and rebinds the wrapper's `exports` (capability uses:
// the program is open and the module stays a factory).
var exports = module.exports = {};
exports.isMain = require.main === module;
