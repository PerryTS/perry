// The cycle is entered by a dynamic import, so its modules are prepared lazily.
console.log("start");
const m = await import("./fixtures/import_cycle/factory.ts");
console.log("dyn", JSON.stringify(m.plain(4)), m.methods(5).next());
