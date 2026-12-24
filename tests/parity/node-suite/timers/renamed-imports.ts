// Functions of node:timers under another local name, and through a default
// import with an uppercase name.
import Timers, {
  clearTimeout as cancel,
  setImmediate as soon,
  setInterval as every,
  setTimeout as after,
} from "node:timers";
import * as Space from "node:timers";

cancel(after(() => console.log("cancelled"), 1));
const ticks = every((label: string) => {
  console.log(label);
  Timers.clearInterval(ticks);
}, 5, "tick");
soon((a: number, b: number) => console.log("soon", a, b), 1, 2);
after(() => console.log("after"), 15);
const held: any = after;
held(() => console.log("held"), 20);
Timers.setTimeout((v: string) => console.log("default", v), 30, "v");
Space.setTimeout((v: string) => console.log("space", v), 40, "v");
console.log(after === Timers.setTimeout, typeof cancel);
