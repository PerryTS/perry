const { inspect } = require("node:util");
console.log(new Uint8Array(12));
console.log(inspect(new Int16Array([1, 200, -2, 4, 5, 6, 7, 8, 9])));
console.log(inspect(new Uint8Array(7)));
console.log(new BigInt64Array(8));
console.log(new Uint16Array(103));
