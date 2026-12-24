// The program names none of the classes the controller is made of.
import { transferableAbortController as make, transferableAbortSignal } from "node:util";
import * as util from "node:util";

const one = make();
console.log(typeof one, typeof one.signal, one.signal.aborted);
one.signal.addEventListener("abort", () => console.log("event"));
one.abort("why");
console.log(one.signal.aborted, one.signal.reason);
const two = util.transferableAbortController();
two.abort();
console.log(two.signal.reason.name, transferableAbortSignal(two.signal) === two.signal);
