// An object without own keys has an empty table; a function has none.
console.table(new Date(0));
console.table(/x/g);
console.table(new Error("message"));
console.table(Object.assign(new Date(0), { a: 1, b: { c: 2 } }));
console.table(function named() {});
console.table(Symbol("s"));
console.table(new Date(0), ["a"]);
