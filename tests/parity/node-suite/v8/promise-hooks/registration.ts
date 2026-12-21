// v8.promiseHooks: the callback given to onInit / onSettled is called later
// by the host with the promise, and each registration returns its stop
// function.
import { promiseHooks } from "node:v8";

let inits = 0;
let settled = 0;
const stopInit = promiseHooks.onInit((promise: any) => {
  if (promise instanceof Promise) inits++;
});
const stopSettled = promiseHooks.onSettled((promise: any) => {
  if (promise instanceof Promise) settled++;
});
Promise.resolve(1).then(() => {
  stopInit();
  stopSettled();
  console.log("init seen:", inits > 0, "settled seen:", settled > 0);
});
