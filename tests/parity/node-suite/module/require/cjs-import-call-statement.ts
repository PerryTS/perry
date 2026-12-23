// A CommonJS file with a statement that starts with import() is still CommonJS.
const entry: any = (await import("./fixtures/import-statement/entry.cjs")).default;
console.log(entry.which, entry.kinds, entry.computed);
while (entry.pending.length < 2) await new Promise((resolve) => setTimeout(resolve, 1));
console.log(entry.pending.sort().join());
