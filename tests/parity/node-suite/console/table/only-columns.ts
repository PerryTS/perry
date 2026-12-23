console.log("table only start");
console.table([{ a: 1, b: 2 }, { a: 3, c: 4 }], ["a"]);
console.log("table only end");
// Every named column shows, also when no row is an object; no rows, no columns.
console.table([1, 2], ["a"]);
console.table(["x", null], ["a", "b"]);
console.table({ x: 1, y: Symbol("s") }, ["10", "a", "2"]);
console.table([], ["a"]);
console.table(new Uint8Array([1, 2]), ["a", "1"]);
console.table(new Float64Array([1, 2]), ["a"]);
console.table(Buffer.from("ab"), ["a"]);
console.table(new Map([["a", 1]]), ["x"]);
