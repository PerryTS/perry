// The error of a `final()` that also gives its stream another _readableState
// still reaches the callback of pipeline().
import { Duplex, Readable, pipeline } from "node:stream";

const sources = {
  generator: async function* () { yield "a"; },
  readable: Readable.from(["a"]),
};
for (const [name, source] of Object.entries(sources)) {
  const other: any = new Readable({ read() {} });
  const stream = new Duplex({
    read() {},
    write(_chunk, _encoding, callback) { callback(); },
    final(this: any, callback) {
      callback(new Error("fin"));
      this._readableState = other._readableState;
      void this.destroyed;
    },
  });
  stream.on("error", () => {});
  await new Promise<void>((resolve) => {
    pipeline(source as any, stream, (error) => {
      console.log(`${name}:`, error?.message);
      resolve();
    });
  });
}
