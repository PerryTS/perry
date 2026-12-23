import { allowedNodeEnvironmentFlags as flags } from "node:process";

// The flag list varies by Node release and counts repeated aliases in forEach.
let visits = 0;
flags.forEach(() => { visits++; });
console.log(flags.size > 0, flags.size === visits, typeof flags.size);
console.log(flags.has("--inspect"), flags.has("--inspect=9229"));
console.log(flags.has("--trace_warnings"), flags.has("--made-up-option"));

const size = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(flags), "size")!;
console.log(typeof size.get, typeof size.set, size.enumerable, size.configurable);
