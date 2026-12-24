console.log("  entry starts", globalThis.requireOrder);
globalThis.requireOrder = "set by entry";
require("./side.cjs");
require("./side.cjs");
console.log("  between");
require("./side.js");
require("./typed.cts");
if (globalThis.requireOrder) require("./conditional.cjs");
if (!globalThis.requireOrder) require("./never.cjs");
try { require("./throws.cjs"); } catch (error) { console.log("  caught", error.message); }
require("./outer.cjs");
require("./polyfill.cjs");
console.log("  after polyfill", globalThis.requireOrder);
const late = () => require("./in-function.cjs");
console.log("  before the function");
late();
console.log("  entry ends");
