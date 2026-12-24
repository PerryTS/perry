const { setTimeout: after, clearTimeout: cancel } = require("node:timers");
const Timers = require("timers");
after(() => console.log("after"), 1);
Timers.setTimeout(() => console.log("module"), 10);
cancel(after(() => console.log("cancelled"), 1));
