// require() of an ES module returns its namespace wherever the call is, not its default export.
(globalThis as any).requireEsmLog = (...values: unknown[]) => console.log(...values);
const entry: any = await import("./fixtures/esm/entry.cjs");
console.log(entry.default.done.a, Object.keys(entry.default).join());
