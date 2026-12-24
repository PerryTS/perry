// parity-env: PERRY_GC_FORCE_EVACUATE=1 PERRY_GC_VERIFY_EVACUATION=1 PERRY_GC_PROTECT_FROMSPACE=1
declare function gc(): void;
class Child extends WritableStream<number> {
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
      console.log(typeof c.error);
    },
  }, {
    get highWaterMark() { console.log("strategy"); return 4; },
  });
  console.log(stream.label);
  console.log(stream.getWriter().desiredSize);
}
run();
