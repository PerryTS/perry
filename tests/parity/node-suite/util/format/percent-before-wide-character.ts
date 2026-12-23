// A "%" before a character that is no specifier is text and takes no argument.
import { format } from "node:util";

console.log(format("100%日圓", 1));
console.log(format("100%日圓 %s", 1, 2));
console.log(format("%é", "x"));
console.log(format("%😀 %d", 3, 4));
console.log(format("%s%日", "k", "l"));
console.log(format("%%日", 1));
console.log(format("%日"));
console.log("100%日圓", 1);
