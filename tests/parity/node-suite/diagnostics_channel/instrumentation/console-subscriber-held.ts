// R-HELD: `subscribe` keeps the function in the runtime's subscribers pool;
// console.* publishes to its `console.<method>` channel, which no
// declaration names. The subscriber runs and sees the arguments.
import { channel } from "node:diagnostics_channel";

class Log { lines: string[] = []; push(s: string) { this.lines.push(s); } }
const log = new Log();
const ch = channel("console.log");
const sub = (args: any[]) => {
  if (args[0] === "seen") return;
  log.push(`${Array.isArray(args)}:${args.length}:${args[0]}:${typeof args[1]}`);
};
ch.subscribe(sub);
console.log("first", 1);
console.log("second", { k: 2 });
ch.unsubscribe(sub);
console.log("third");
console.log("seen", log.lines.join("|"));
