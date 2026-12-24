// User callbacks that allocate a lot, so that a collection runs inside them:
// what the stream still has to do after them happens.
import { Readable, Writable, pipeline } from "node:stream";

let sum = 0;
const allocate = () => {
  const held: { i: number; s: string }[] = [];
  for (let i = 0; i < 400000; i++) held.push({ i, s: `x${i}` });
  sum += held.length;
};
const settles = (label: string, run: (done: (text: string) => void) => void) =>
  new Promise<void>((resolve) => {
    const late = setTimeout(() => (console.log(label, "never settles"), resolve()), 5000);
    run((text) => {
      clearTimeout(late);
      console.log(label, text);
      resolve();
    });
  });
const later = <T>(value: T) => new Promise<T>((resolve) => setTimeout(() => resolve(value), 1));

for (let k = 0; k < 3; k++) {
  for (const fails of [true, false]) {
    await settles(fails ? "source fails" : "source closes", (done) => {
      const source = new Readable({ read() {} });
      const sink = new Writable({
        write: (_chunk, _encoding, callback) => callback(),
        destroy(error, callback) {
          allocate();
          callback(error);
        },
      });
      pipeline(source, sink, (error) => done(`${k} ${error?.message}`));
      if (fails) source.emit("error", new Error("boom"));
      else source.destroy();
    });
  }

  const promises = () => [Promise.resolve({ k }), later({ k: k + 10 }), Promise.resolve({ k: k + 20 })];
  await settles("promises", (done) => {
    const seen: number[] = [];
    const source = Readable.from(promises());
    source.on("data", (item) => {
      allocate();
      seen.push(item.k);
    });
    source.on("end", () => done(seen.join()));
  });
  await settles("promises into a sink", (done) => {
    const seen: number[] = [];
    const sink = new Writable({
      objectMode: true,
      write(item, _encoding, callback) {
        allocate();
        seen.push(item.k);
        callback();
      },
    });
    pipeline(Readable.from(promises()), sink, (error) => done(`${error?.message} ${seen}`));
  });
  await settles("a promise that rejects", (done) => {
    const source = Readable.from([later(1), later(2).then(() => Promise.reject(new Error("no")))]);
    let error = "";
    source.on("data", () => allocate());
    source.on("error", (reason) => {
      allocate();
      error = reason.message;
    });
    source.on("close", () => done(`${error}, destroyed ${source.destroyed}`));
  });
}
console.log(sum > 0);
process.exit(0);
