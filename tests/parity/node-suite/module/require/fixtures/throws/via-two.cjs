try {
  exports.r = require("./shared.cjs");
} catch (e) {
  exports.r = "two: " + e.message;
}
