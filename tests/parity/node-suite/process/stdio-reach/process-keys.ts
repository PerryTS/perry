// K-B1: process as a value (Object.keys) reaches the stdio streams.
const keys = Object.keys(process);
console.log(keys.length > 10);
const p: any = process;
const name = ["stdout", "x"].find((n) => n in p) as string;
p[name].write("via keys\n");
