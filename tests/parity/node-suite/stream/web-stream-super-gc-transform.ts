// parity-gc: stress
declare function gc(): void;
class Child extends TransformStream<number> {
  constructor(...args: any[]) { super(...args); }
  label = "initialized";
}
async function run() {
  const stream = new Child({
    get readableType() {
      if (typeof gc === "function") gc();
      console.log("getter");
      return undefined;
    },
    start(c: any) {
      if (typeof gc === "function") gc();
      console.log("start");
      c.enqueue(c.desiredSize);
    },
  }, {
    get highWaterMark() { console.log("strategy"); return 4; },
  }, { highWaterMark: 7 });
  console.log(stream.label);
  console.log((await stream.readable.getReader().read()).value);
}
run();
