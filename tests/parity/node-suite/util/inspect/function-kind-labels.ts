// Generator and async functions print their kind, and its toStringTag under showHidden.
import { inspect } from "node:util";
function* g() {}
async function am() {}
async function* ag() {}
const arrowA = async () => {};
console.log(g, am, ag, arrowA);
console.log(inspect(g, { showHidden: true }));
console.log(inspect(am, { showHidden: true }));
console.log(inspect(ag, { showHidden: true }));
console.log(inspect(arrowA, { showHidden: true }));
console.log("%o", am);
const anonG = [function* () {}][0];
console.log(anonG, [async function () {}][0]);
console.log({ g, am });
class K { *gm() {} async am() {} }
console.log(K.prototype.gm, new K().am);
