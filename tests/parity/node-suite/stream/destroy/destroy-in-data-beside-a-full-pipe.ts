import { Readable, Writable } from "node:stream";

// A pipe is one more 'data' listener, called in its turn. In front of the listener
// that destroys the source, its full destination has paused the flow already;
// behind it, the destroyed source cannot pause and hands out what is buffered.
for (const pipeFirst of [true, false]) {
  const source = new Readable({ read() {} });
  for (let i = 0; i < 6; i++) source.push(`c${i}`);
  const log: string[] = [];
  const sink = new Writable({
    highWaterMark: 1,
    write(chunk, _encoding, done) {
      log.push(`write ${chunk}`);
      setImmediate(done);
    },
  });
  if (pipeFirst) source.pipe(sink);
  source.on("data", (chunk) => {
    log.push(`data ${chunk}`);
    source.destroy();
  });
  if (!pipeFirst) source.pipe(sink);
  await new Promise<void>((done) => source.on("close", () => done()));
  for (let i = 0; i < 10; i++) await new Promise<void>((done) => setImmediate(done));
  console.log(pipeFirst, log.join());
}
