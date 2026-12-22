// `import { promises } from "node:timers"` binds the same object as the
// default export of `node:timers/promises` and as `timers.promises` (#16344).
import timers, { promises } from "node:timers";
import timersPromisesDefault, * as timersPromises from "node:timers/promises";

console.log("named type:", typeof promises);
console.log("named === default.promises:", promises === (timers as any).promises);
console.log("named === timers/promises default:", promises === timersPromisesDefault);
console.log(
  "member identities:",
  [
    promises.setTimeout === timersPromises.setTimeout,
    promises.setImmediate === timersPromises.setImmediate,
    promises.setInterval === timersPromises.setInterval,
    promises.scheduler === timersPromises.scheduler,
  ].join(","),
);
console.log("setTimeout resolves:", await promises.setTimeout(1, "value"));
console.log("setImmediate resolves:", await promises.setImmediate("next"));
