// AbortController and AbortSignal inspect as their signal state only.
import util from "node:util";

const controller = new AbortController();
console.log(controller);
console.log(controller.signal);
console.log([controller.signal], { nested: { controller } });
controller.abort("done");
console.log(controller, util.inspect(controller.signal));
console.log(AbortSignal.abort());
console.log(util.transferableAbortController());

// customInspect: false (and console.dir) show the plain object layout.
const plainController = new AbortController();
console.log(util.inspect(plainController, { customInspect: false }));
console.log(util.inspect(plainController.signal, { customInspect: false }));
console.dir(plainController);
