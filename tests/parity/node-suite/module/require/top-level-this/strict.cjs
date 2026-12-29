"use strict";
this.strict = 1;
exports.same = this === module.exports;
exports.fn = (function () { return this; })() === undefined;
