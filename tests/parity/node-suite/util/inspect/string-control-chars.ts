// util.inspect of a string writes C0 controls, DEL and the C1 range as \xHH
// (uppercase hex), the same way at top level as inside an array.
import { format, inspect } from "node:util";

console.log(JSON.stringify(inspect("a\0b")));
console.log(JSON.stringify(inspect("x\x01\x1by\x7f")));
console.log(JSON.stringify(inspect(["\0", "\x7f"])));
console.log(JSON.stringify(inspect("\b\f\v\x85\x9f\xa0")));
console.log(JSON.stringify(inspect("tab\tnl\ncr\r")));
console.log(JSON.stringify(inspect({ "k\x01": 1 })));
console.log(JSON.stringify(inspect(new String("\x03"))));
console.log(JSON.stringify(format("%o", "\x02")));
// A key holding a single quote is double-quoted; its controls are escaped too.
console.log(JSON.stringify(inspect({ "a'\x01": 1, "'\b\x1b[31m\x9f": 2 })));
// Node picks the quote that avoids an escape: " for a single quote, a backtick
// when both occur, and ' again when all three do.
console.log(JSON.stringify(inspect("it's")), JSON.stringify(inspect("a'b\"c")));
console.log(JSON.stringify(inspect("a`b'\"c${")));
console.log(JSON.stringify(inspect(new String("it's"))), JSON.stringify(format("%o", "it's")));
console.log(JSON.stringify(inspect({ "a'\"b": 1 })));
