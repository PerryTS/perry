const whole = () => require("./data.json");
function version() {
  const { version } = require("./data.json");
  return version;
}
exports.read = () => [whole() === whole(), version(), require("./array.json").length];
