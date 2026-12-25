// finished() on a Duplex that is closed already: the callback gets an error
// unless both sides were done.
import { Duplex, finished } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));

for (const ends of [true, false]) {
  const stream = new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(); } });
  stream.push("a");
  stream.push(null);
  stream.resume();
  if (ends) stream.end();
  await settle();
  stream.destroy();
  await settle();
  await new Promise<void>((resolve) => {
    finished(stream, (error: any) => {
      console.log(ends ? "finished:" : "unfinished:", error?.code);
      resolve();
    });
  });
}
