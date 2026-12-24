console.log("  requirer starts");
require("./also-imported.cjs");
console.log("  requirer ends", globalThis.alsoImported);
