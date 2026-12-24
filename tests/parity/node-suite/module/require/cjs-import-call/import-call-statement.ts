// A CommonJS file with a statement that starts with import() is still CommonJS.
const entry: any = (await import("./fixtures/entry.cjs")).default;
console.log(entry.which, entry.kinds);
while (entry.pending.length < 2) await new Promise((resolve) => setTimeout(resolve, 1));
console.log(entry.pending.sort().join());
