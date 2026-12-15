// K-B1: a computed key on process reaches the stdio streams.
const k = "std" + "out";
(process as any)[k].write("computed\n");
const e = ["std", "err"].join("");
console.log(typeof (process as any)[e].write);
