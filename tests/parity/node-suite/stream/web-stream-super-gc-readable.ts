// parity-env: PERRY_GC_FORCE_EVACUATE=1 PERRY_GC_VERIFY_EVACUATION=1 PERRY_GC_PROTECT_FROMSPACE=1
declare function gc(): void;
class Child extends ReadableStream<number> {
  constructor(...args: any[]) { super(...args); }
  label = "initialized";
}
async function run() {
  const stream = new Child({
    get type() {
      if (typeof gc === "function") gc();
      console.log("getter");
      return undefined;
    },
    start(c: any) {
      if (typeof gc === "function") gc();
      console.log("start");
      c.enqueue(c.desiredSize); c.close();
    },
  }, {
    get highWaterMark() { console.log("strategy"); return 4; },
  });
  console.log(stream.label);
  console.log((await stream.getReader().read()).value);
}
run();
