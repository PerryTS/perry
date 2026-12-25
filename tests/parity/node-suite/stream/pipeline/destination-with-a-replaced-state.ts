// pipeline() into a live Duplex that has the _readableState of another stream.
import { Duplex, Readable, pipeline } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
const ended = () => {
  const stream = new Readable({ read() {} });
  stream.push("a");
  stream.push(null);
  return stream;
};
const destroyed = () => new Readable({ read() {} }).destroy();
const empty = () => new Readable({ read() {} });

for (const [sourceName, source] of Object.entries({ ended, destroyed })) {
  for (const [donorName, donor] of Object.entries({ destroyed, empty })) {
    const from = source();
    const other: any = donor();
    await settle();
    const stream: any = new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(); } });
    stream.on("error", () => {});
    stream._readableState = other._readableState;
    const calls: unknown[] = [];
    try {
      pipeline(from, stream, (error: any) => calls.push(error?.code ?? "done"));
    } catch (error: any) {
      calls.push(`throws ${error.code}`);
    }
    await settle();
    console.log(`${sourceName} into a Duplex with a state that is ${donorName}:`, calls);
  }
}
