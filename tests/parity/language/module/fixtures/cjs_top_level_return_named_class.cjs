class B {}
exports.before = 1;
if (typeof B === "function") { return; }
exports.B = B;
