// Node warns when a module reads a property that a module it is in a cycle
// with does not have yet. It does so only when the unfinished exports are an
// ordinary object: not a function, class, array, instance, Proxy, an object
// without a prototype, or a transpiled ES module. What decides is the object
// `require` returned, not the exports the module ends with.
require("./fixtures/require_cycle_warning/plain_lib.cjs");
require("./fixtures/require_cycle_warning/pattern_lib.cjs");
require("./fixtures/require_cycle_warning/call_lib.cjs");
require("./fixtures/require_cycle_warning/function_lib.cjs");
require("./fixtures/require_cycle_warning/class_lib.cjs");
require("./fixtures/require_cycle_warning/array_lib.cjs");
require("./fixtures/require_cycle_warning/instance_lib.cjs");
require("./fixtures/require_cycle_warning/null_lib.cjs");
require("./fixtures/require_cycle_warning/proxy_lib.cjs");
require("./fixtures/require_cycle_warning/marked_lib.cjs");
require("./fixtures/require_cycle_warning/unmarked_lib.cjs");
require("./fixtures/require_cycle_warning/replaced_lib.cjs");
require("./fixtures/require_cycle_warning/text_lib.cjs");
console.log("plain", require("./fixtures/require_cycle_warning/plain_back.cjs").seen);
console.log("pattern", require("./fixtures/require_cycle_warning/pattern_back.cjs").seen);
console.log("call", require("./fixtures/require_cycle_warning/call_back.cjs").seen);
console.log("function", require("./fixtures/require_cycle_warning/function_back.cjs").seen);
console.log("class", require("./fixtures/require_cycle_warning/class_back.cjs").seen);
console.log("array", require("./fixtures/require_cycle_warning/array_back.cjs").seen);
console.log("instance", require("./fixtures/require_cycle_warning/instance_back.cjs").seen);
console.log("null", require("./fixtures/require_cycle_warning/null_back.cjs").seen);
console.log("proxy", require("./fixtures/require_cycle_warning/proxy_back.cjs").seen);
console.log("marked", require("./fixtures/require_cycle_warning/marked_back.cjs").seen);
console.log("unmarked", require("./fixtures/require_cycle_warning/unmarked_back.cjs").seen);
console.log("replaced", require("./fixtures/require_cycle_warning/replaced_back.cjs").seen);
console.log("text", require("./fixtures/require_cycle_warning/text_back.cjs").seen);
const plain = require("./fixtures/require_cycle_warning/plain_back.cjs");
console.log(plain.later(), plain.asked, plain.stored);
