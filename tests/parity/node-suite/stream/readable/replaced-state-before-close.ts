// The flags of a _readableState given to a Readable between its destruction
// and its 'close'.
import { Readable } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 25));
const healthy = (): any => new Readable({ read() {} });
const flags = (stream: any) => {
  const { closed, closeEmitted, destroyed } = stream._readableState;
  return { closed: stream.closed, state: { closed, closeEmitted, destroyed } };
};
{
  const stream: any = new Readable({ read() {} });
  stream.on("error", () => { stream._readableState = healthy()._readableState; });
  stream.destroy(new Error("bad"));
  await settle();
  console.log("in an 'error' listener:", flags(stream));
}
for (const later of [true, false]) {
  const stream: any = new Readable({
    read() {},
    destroy(_error, callback) { later ? setTimeout(callback, 5) : callback(); },
  });
  stream.on("end", () => {
    queueMicrotask(() => {
      stream._readableState = healthy()._readableState;
      void stream.closed;
    });
  });
  stream.push(null);
  stream.resume();
  await settle();
  console.log(later ? "during a slow _destroy:" : "after a sync _destroy:", flags(stream));
}
for (const own of [undefined, new Error("own")]) {
  const donor = healthy();
  donor.on("error", () => {});
  donor.destroy(new Error("donor"));
  await settle();
  donor.destroyed = false;
  const stream = healthy();
  stream.on("error", () => {});
  stream.destroy(own);
  stream._readableState = donor._readableState;
  await settle();
  const { errored, errorEmitted } = stream._readableState;
  console.log("a state that failed before:", stream.errored?.message, errored?.message, errorEmitted);
}
