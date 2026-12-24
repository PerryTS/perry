// Size is synchronous even during startup. Once started, an idle writer
// invokes the sink before returning its write promise.
async function check(delayed: boolean) {
  const sink = new WritableStream<number>({
    start() {
      console.log("start", delayed);
      if (delayed) return Promise.resolve().then(() => console.log("started"));
    },
    write(n) { console.log("write", n); },
  }, {
    size(n) { console.log("size", n); return 1; },
  });
  const writer = sink.getWriter();
  console.log("before");
  const pending = writer.write(1);
  console.log("submitted");
  await Promise.resolve();
  console.log("job");
  await pending;
  console.log("accepted");
  const next = writer.write(2);
  console.log("returned");
  await next;
  await writer.close();
  console.log("done");
}
async function run() {
  await check(false);
  await check(true);
}
run();
