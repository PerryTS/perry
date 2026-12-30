// What an alias shows of a module that is required back while it runs: a
// property before and after its store, the old exports once `module.exports`
// is replaced, and the same with a class as the exports.
const forms = [
  ["computed", require("./fixtures/require_back/exports_computed_lib.cjs"), require("./fixtures/require_back/exports_computed_back.cjs")],
  ["literal", require("./fixtures/require_back/exports_literal_lib.cjs"), require("./fixtures/require_back/exports_literal_back.cjs")],
];
for (const [name, lib, back] of forms) {
  console.log(name, "early", back.early);
  console.log(name, "late", back.late(), back.lib() === lib, lib.x, lib.late);
}

const classes = [
  ["computed", require("./fixtures/require_back/class_computed_lib.cjs"), require("./fixtures/require_back/class_computed_back.cjs")],
  ["literal", require("./fixtures/require_back/class_literal_lib.cjs"), require("./fixtures/require_back/class_literal_back.cjs")],
];
for (const [name, lib, back] of classes) {
  console.log(name, "class early", back.early);
  console.log(name, "class late", back.late(), back.lib() === lib, new lib(3).hi(), lib.kind);
  console.log(name, "class made", new (back.lib())(4).hi(), new back.Sub(5).hi(), new back.Sub(5) instanceof back.lib());
}
