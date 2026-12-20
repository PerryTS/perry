import { parentPort } from "node:worker_threads";
function cell() {
  let v = 0;
  const put = (x: number) => {
    v = x | 0;
  };
  const get = () => v;
  return { put, get };
}
parentPort!.on("message", (values: number[]) => {
  const c = cell();
  const back: number[] = [];
  for (const x of values) {
    c.put(x);
    back.push(c.get());
  }
  parentPort!.postMessage({ back, last: c.get(), poison: back[0] === -1330639093 });
});
