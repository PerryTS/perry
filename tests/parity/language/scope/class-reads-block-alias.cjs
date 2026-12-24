// A class reads a `require` alias that a block declares, and declares again.
{
  var util = require("util");
  var util;
}
class Reader { read() { return typeof util.inspect; } }
exports.Reader = Reader;
console.log(new Reader().read());
// This read of `this` keeps the module in a function.
console.log(typeof this);
