import * as fs from "node:fs";
const s: any = fs.statfsSync(".");
const d = (s: any) => console.log(s.constructor.name, Object.prototype.toString.call(s), Object.getPrototypeOf(s) === Object.prototype, Object.keys(s).join(), Object.getOwnPropertyNames(Object.getPrototypeOf(s)).join(), typeof s.bsize);
d(s); d(fs.statfsSync(".", { bigint: true }));
fs.statfs(".", (e, x: any) => { d(x); console.log(x.constructor === s.constructor, x instanceof s.constructor); fs.promises.statfs(".").then(d); });
console.log("StatFs" in fs);
