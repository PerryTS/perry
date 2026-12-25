import { box, call } from "./redeclared-exports.mjs";
export async function early() {
  return Promise.all([(async () => box.m(await 0))(), (async () => call(await 0))()]);
}
