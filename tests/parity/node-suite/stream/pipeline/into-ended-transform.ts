// The program ended the Transform in the middle before pipeline() got it. The
// chunk of the source has nowhere to go, so the pipeline fails, also when the
// sink takes the old data at once and finishes before that chunk is refused.
import { PassThrough, pipeline, Readable, Writable } from "node:stream";

const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));

for (const slow of [false, true]) {
  for (const chunks of [["new"], []]) {
    const ended = new PassThrough();
    ended.end("old");
    await wait(5);
    const log: string[] = [];
    const sink = new Writable({
      write(chunk, _encoding, callback) {
        log.push(String(chunk));
        if (slow) setTimeout(callback, 1);
        else callback();
      },
    });
    const source = Readable.from(chunks);
    pipeline(source, ended, sink, (error: any) => log.push(`callback ${error ? error.code : "ok"}`));
    await wait(30);
    console.log(slow ? "slow" : "sync", chunks.length, log.join(), source.destroyed, ended.destroyed, sink.destroyed);
  }
}
