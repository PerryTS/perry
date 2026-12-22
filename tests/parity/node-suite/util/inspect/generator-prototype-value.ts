// A generator function's prototype prints its real value under showHidden.
import { inspect } from "node:util";
function* g() {}
(g as any).prototype = 42;
console.log(inspect(g, { showHidden: true }));
function* g2() {}
(g2 as any).prototype.x = 1;
console.log(inspect(g2, { showHidden: true }));
async function* ag() {}
(ag as any).prototype = { y: 2 };
console.log(inspect(ag, { showHidden: true }));
