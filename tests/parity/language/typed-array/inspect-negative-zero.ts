// console.log and inspect show -0 of a float array; join and JSON do not.
import { format, inspect } from "node:util";

console.log(new Float64Array([-0]), new Float32Array([-0, 0, 1.5]), new Float16Array([-0]));
console.log(new Float64Array([-0, 0, NaN, -Infinity]));
console.log([new Float64Array([-0])], { t: new Float32Array([-0]) });
console.log(inspect(new Float64Array([-0])), format("%O", new Float64Array([-0])));
console.log(new Int32Array([-0]), new BigInt64Array([-0n]));
console.log(String(new Float64Array([-0])), new Float64Array([-0]).join(), JSON.stringify(new Float64Array([-0])));
