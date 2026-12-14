exports.count = function () { return arguments.length };
exports.who = function () { return this === exports };
exports.third = function (a) { return [a, arguments[2], arguments.length] };
function named() { return [this === module.exports, arguments.length] }
module.exports.named = named;
