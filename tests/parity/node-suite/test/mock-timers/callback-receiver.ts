// The mock calls the callbacks of all three functions with `this` undefined.
import { mock } from "node:test";

function show(this: unknown, name: string) {
  console.log(name, this === undefined);
}
mock.timers.enable({ apis: ["setTimeout", "setInterval", "setImmediate"] });
setImmediate(show, "setImmediate");
setTimeout(show, 1, "setTimeout");
const interval = setInterval(show, 2, "setInterval");
mock.timers.tick(2);
clearInterval(interval);
mock.timers.reset();
