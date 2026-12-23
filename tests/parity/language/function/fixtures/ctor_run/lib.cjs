"use strict";
function Far(a, b) { this.x = a; this.y = b; this.z = null; }
Far.prototype.reset = function (a) { this.x = a; this.y = a; this.z = a; };
exports.Far = Far;
exports.make = function (a) { return new exports.Far(a, 2); };
