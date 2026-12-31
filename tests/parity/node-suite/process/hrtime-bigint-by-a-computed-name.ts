import { hrtime } from "node:process";
const k = ["big", "int"].join("");
console.log(typeof (hrtime as any)[k]());
