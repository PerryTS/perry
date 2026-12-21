// `var module = ...` rebinds the local only: the module record is untouched.
var module = { exports: { fake: 1 } };
module.exports.fake = 2;
exports.real = typeof module.exports.fake;
