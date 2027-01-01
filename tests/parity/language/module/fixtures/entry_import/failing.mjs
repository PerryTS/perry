process.on("uncaughtException", (error, origin) => console.log("caught", error.message, origin));
const load = () =>
  import("../../entry-import-after-a-failed-dependency.mjs").then(
    () => console.log("import settled"),
    (error) => console.log("import failed", error.message),
  );
load();
console.log("dependency body");
setTimeout(load, 5);
throw new Error("dependency failed");
