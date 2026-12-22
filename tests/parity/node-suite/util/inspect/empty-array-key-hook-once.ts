// An inspect hook on an empty array's named key runs once per inspection.
import { inspect } from "node:util";
let calls = 0;
const a: any = [];
a.x = { [inspect.custom]() { return ++calls; } };
console.log(inspect(a), calls);
console.log([a], calls);
