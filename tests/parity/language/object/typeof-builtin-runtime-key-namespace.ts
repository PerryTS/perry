// A store into a namespace under a key known only at run time, and a `delete`.
const key = (x: string): string => JSON.parse(JSON.stringify([x]))[0];
console.log("before", typeof Math.min, typeof Math.max, typeof Number.isNaN);
(Math as any)[key("min")] = "x";
console.log("store", typeof Math.min, typeof Math.max);
delete (Math as any).max;
console.log("delete", typeof Math.max, typeof Math.min);
delete (Number as any)[key("isNaN")];
console.log("delete run-time key", typeof Number.isNaN, typeof Number.isFinite);
