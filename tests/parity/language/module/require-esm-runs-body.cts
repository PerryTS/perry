// #11826: require() of an ES module still evaluates its body, once, and
// returns its namespace.
const ns = require("./fixtures/ns_populate_11826/esm_target.ts");
console.log("after", ns.V, ns.L);
const again = require("./fixtures/ns_populate_11826/esm_target.ts");
console.log(again === ns);
