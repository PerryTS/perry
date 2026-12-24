// A stream that gets the `_readableState` of a stream that was destroyed or
// failed: the flags come along with the state, and those of the writable side
// stay as they are.
import { Duplex, PassThrough, Readable, isDestroyed, isReadable } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
const message = (error: any) => error?.message;
const flags = (s: any) => {
  const [r, w] = [s._readableState, s._writableState];
  return [
    s.destroyed, s.closed, message(s.errored), isReadable(s), (isDestroyed as any)(s),
    "R", r.destroyed, r.closed, r.closeEmitted, message(r.errored), r.errorEmitted,
    "W", w?.destroyed, w?.closed, message(w?.errored),
  ].join();
};
const watched = (stream: any, log: string[]) => {
  stream.on("error", (error: any) => log.push("error " + error.message));
  for (const name of ["end", "close"]) stream.on(name, () => log.push(name));
  return stream;
};
const donors: Record<string, () => any> = {
  destroyed: () => new Readable({ read() {} }).destroy(),
  failed: () => new Readable({ read() {} }).on("error", () => {}).destroy(new Error("donor")),
  "failed PassThrough": () => new PassThrough().on("error", () => {}).destroy(new Error("donor")),
};
const receivers: Record<string, () => any> = {
  Duplex: () => new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(); } }),
  "failed Duplex": () => new Duplex({ read() {}, write() {} }).on("error", () => {}).destroy(new Error("own")),
  Readable: () => new Readable({ read() {} }),
};

for (const [donorName, donate] of Object.entries(donors)) {
  for (const [name, make] of Object.entries(receivers)) {
    const donor = donate();
    const stream = make();
    await settle();
    const log: string[] = [];
    watched(stream, log);
    const own = stream._readableState;
    const before = flags(stream);
    stream._readableState = donor._readableState;
    console.log(donorName, "->", name, flags(stream));
    // One destroyed side is enough for destroy() to do nothing.
    stream.destroy(new Error("again"));
    await settle();
    console.log("  destroy()", flags(stream) , log.join());
    stream._readableState = own;
    console.log("  back", flags(stream) === before);
    stream._readableState = donor._readableState;
    stream.destroyed = false;
    console.log("  destroyed = false", flags(stream));
    stream.destroyed = true;
    console.log("  destroyed = true", flags(stream));
  }
}

// The state of a live stream, destroyed with its new stream.
for (const make of [receivers.Duplex, receivers.Readable]) {
  const log: string[] = [];
  const stream = watched(make(), log);
  stream._readableState = (new Readable({ read() {} }) as any)._readableState;
  stream.destroy(new Error("both"));
  await settle();
  console.log("destroyed after", flags(stream), log.join());
}
