import * as v8 from "node:v8";
const hooks = v8.default.promiseHooks;
console.log(hooks === v8.promiseHooks, hooks === v8.default.promiseHooks);
console.log(typeof hooks.onInit, hooks.onInit === v8.promiseHooks.onInit);
