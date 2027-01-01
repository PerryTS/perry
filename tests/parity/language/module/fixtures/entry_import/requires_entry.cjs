console.log("so far", Object.keys(require("../../entry-required-by-its-dependency.cjs")).join());
import("../../entry-required-by-its-dependency.cjs").then((ns) => console.log("import settled", ns.default.late));
console.log("dependency body");
