import("../worker-entry-imported-by-its-dependency.mjs").then((ns) => globalThis.say(`import settled ${ns.value}`));
globalThis.ran = "dependency first";
