process.on("uncaughtException", (error) => console.log("caught", error.message));
import("../../entry-imported-by-its-dependency.mjs").then(
  (ns) => console.log("import settled", ns.value),
  (error) => console.log("import failed", error.message),
);
console.log("second body");
