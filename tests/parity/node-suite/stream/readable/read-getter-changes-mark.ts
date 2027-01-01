import { Readable } from "node:stream";

// node looks `_read` up before it reads `highWaterMark`: an accessor that
// changes the mark decides what its own hook is asked for.
const source: any = new Readable({ objectMode: true, highWaterMark: 2 });
source._read = () => {};
source.push({ i: 0 });
source.push({ i: 1 });
source.on("data", (chunk: any) => console.log("data", chunk.i));
source.on("end", () => console.log("end"));
source.once("resume", () => {
  const hook = function (this: any, size: number) {
    console.log("asked for", size);
    this.push(null);
  };
  Object.defineProperty(source, "_read", {
    configurable: true,
    get() {
      source._readableState.highWaterMark = 32;
      Object.defineProperty(source, "_read", { value: hook, configurable: true });
      return hook;
    },
  });
});
