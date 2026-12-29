// A replaced process.hrtime.bigint is what every form of the call runs.
import { hrtime, hrtime as clock } from "node:process";
import proc from "node:process";
const real = process.hrtime.bigint;
(process.hrtime as any).bigint = (...args: unknown[]) => "replaced " + args.length;
console.log((process.hrtime as any).bigint(), process.hrtime!.bigint(), (process.hrtime).bigint(), process.hrtime.bigint());
console.log((process.hrtime as any).bigint(1), (hrtime as any).bigint(1, 2), hrtime.bigint(), clock!.bigint(), proc.hrtime.bigint());
process.hrtime.bigint = real;
console.log(typeof (process.hrtime as any).bigint(), typeof hrtime.bigint(), typeof process.hrtime.bigint());
