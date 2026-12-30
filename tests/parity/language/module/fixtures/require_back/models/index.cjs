const fs = require("fs");
const models = {};
module.exports = models;
models.define = (name) => name + "!";
for (const file of fs.readdirSync(__dirname)) if (/^back/.test(file)) models[file] = require("./" + file);
models.done = true;
