import { Readable } from "node:stream";

// A 'readable' listener keeps the stream out of flowing mode: readableFlowing
// is false beside it, resumed or not, and null again without it.
const wait = () => new Promise((done) => setTimeout(done, 2));
for (const resumeFirst of [true, false]) {
  const stream = new Readable({ read() {} });
  const seen: unknown[] = [];
  const note = () => seen.push(stream.readableFlowing, stream.isPaused());
  note();
  if (resumeFirst) stream.resume();
  note();
  stream.on("readable", () => {});
  note();
  if (!resumeFirst) stream.resume();
  note();
  await wait();
  note();
  stream.pause();
  note();
  stream.resume();
  note();
  await wait();
  stream.removeAllListeners("readable");
  await wait();
  seen.push(stream.readableFlowing);
  stream.on("data", () => {});
  note();
  console.log(resumeFirst ? "resume first" : "listener first", seen.join(" "));
}
