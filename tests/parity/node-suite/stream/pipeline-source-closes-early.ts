// A source that closes before its 'end' fails a pipeline that ends in a
// function, also when a stream stands between the two or when it closed before
// the call: the callback runs once.
import { PassThrough, pipeline } from "node:stream";

const all = async (source: AsyncIterable<any>) => {
  let text = "";
  for await (const chunk of source) text += chunk;
  return text;
};
const run = (label: string, source: PassThrough, stages: any[]) =>
  new Promise<void>((resolve) => {
    let calls = 0;
    const args: any[] = [source, ...stages, all];
    const timer = setTimeout(() => {
      console.log(label, "no callback");
      resolve();
    }, 1000);
    (pipeline as any)(...args, (error: any, value: any) => {
      calls++;
      clearTimeout(timer);
      setTimeout(() => {
        console.log(label, error ? error.code || error.message : "ok", value, "calls", calls);
        resolve();
      }, 20);
    });
  });

for (let count = 0; count < 3; count++) {
  const stages = () => Array.from({ length: count }, () => new PassThrough());

  const withData = new PassThrough();
  withData.write("part");
  setTimeout(() => withData.destroy(), 5);
  await run(`${count} closed after a chunk`, withData, stages());

  const empty = new PassThrough();
  setTimeout(() => empty.destroy(), 5);
  await run(`${count} closed while empty`, empty, stages());

  const failed = new PassThrough();
  failed.write("part");
  setTimeout(() => failed.destroy(new Error("boom")), 5);
  await run(`${count} failed after a chunk`, failed, stages());

  const closed = new PassThrough();
  closed.write("part");
  closed.destroy();
  await new Promise((resolve) => setTimeout(resolve, 5));
  await run(`${count} closed before the call`, closed, stages());

  const broken = new PassThrough();
  broken.on("error", () => {});
  broken.write("part");
  broken.destroy(new Error("boom"));
  await new Promise((resolve) => setTimeout(resolve, 5));
  await run(`${count} failed before the call`, broken, stages());

  const whole = new PassThrough();
  whole.write("one");
  setTimeout(() => whole.end("two"), 5);
  await run(`${count} ended`, whole, stages());
}
