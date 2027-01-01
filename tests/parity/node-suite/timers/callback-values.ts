// What a timer takes as its callback and what it refuses.
const values: any[] = [undefined, null, 5, "x", {}, Symbol("q"), Buffer.from("abc"), new Proxy({}, {})];
for (const value of values) {
  try {
    setTimeout(value, 0);
    console.log("taken");
  } catch (e: any) {
    console.log(e.name, e.code, e.message);
  }
}

const o = {
  m(x: any) {
    console.log("method", x);
  },
};
setTimeout(new Proxy(() => console.log("proxy"), {}), 0);
setTimeout(o.m, 0, 1);
setTimeout(() => setImmediate((x: any) => console.log("immediate", x), 7), 1);
queueMicrotask(() => console.log("microtask"));
