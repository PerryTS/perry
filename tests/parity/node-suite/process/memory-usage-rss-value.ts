// process.memoryUsage.rss is a function however a program gets to it.
import { memoryUsage } from "node:process";
import proc from "node:process";
const d = Object.getOwnPropertyDescriptor(process.memoryUsage, "rss")!;
console.log(typeof d.value, d.writable, d.enumerable, d.configurable, d.value.name, d.value.length);
console.log(typeof process.memoryUsage.rss, typeof memoryUsage.rss, typeof proc.memoryUsage.rss);
const { rss } = memoryUsage;
console.log(rss ? typeof rss() : "none", rss === process.memoryUsage.rss);
const untyped: any = process.memoryUsage;
const now = untyped.rss ? () => untyped.rss() : () => "fallback";
console.log(typeof now(), typeof untyped["r" + "ss"]());
console.log(typeof process.memoryUsage?.rss(), typeof memoryUsage?.rss());
console.log(rss() > 0, Object.keys(process.memoryUsage));
const own = (process: any) => typeof process.memoryUsage.rss;
console.log(own({ memoryUsage: { rss: 1 } }));
