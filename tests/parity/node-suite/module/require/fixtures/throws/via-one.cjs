try {
  exports.r = require("./shared.cjs");
} catch (e) {
  exports.r = "one: " + e.message;
}
