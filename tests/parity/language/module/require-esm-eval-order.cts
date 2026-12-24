// #15749: require() of an ES module evaluates it at the call, after the
// requiring file's earlier statements, and only once.
console.log("before");
const ns = require("./fixtures/require_esm_order_15749/esm_target.ts");
console.log("after", ns.V);
console.log(require("./fixtures/require_esm_order_15749/esm_target.ts") === ns);
