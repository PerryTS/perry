exports.x = 1;
exports.y = "two";
exports.f = function (v) { return v * 10; };
exports.readLate = function () { return exports.late; };
