exports.first = require("./reload.json").v;
const data = require("./reload.json");
data.v = 2;
exports.same = [require("./reload.json") === data, require("./reload.json").v];
delete require.cache[require.resolve("./reload.json")];
exports.reloaded = [require("./reload.json") === data, require("./reload.json").v];
exports.computed = (name) => require("./" + name).length;
