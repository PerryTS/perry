// The reader of a web stream gives up without a reason: a stream that is not
// finished is destroyed with an AbortError.
import { PassThrough, Readable } from "node:stream";

const wait = () => new Promise((done) => setTimeout(done, 5));
const sources: Record<string, () => Readable> = {
  idle: () => new Readable({ read() {} }),
  readable: () => {
    const stream = new Readable({ read() {} });
    stream.push("a");
    return stream;
  },
  duplex: () => {
    const stream = new PassThrough();
    stream.write("a");
    return stream;
  },
  ended: () => Readable.from(["a"]),
};
const reasons: [string, unknown[]][] = [["none", []], ["null", [null]], ["text", ["enough"]], ["error", [new Error("enough")]]];
for (const [name, make] of Object.entries(sources)) {
  for (const [kind, reason] of reasons) {
    const stream = make();
    const events: string[] = [];
    stream.on("error", (error: any) => events.push(`error ${error?.name} ${error?.code}`));
    stream.on("close", () => events.push("close"));
    const reader = Readable.toWeb(stream).getReader();
    if (name !== "idle") await reader.read();
    if (name === "ended") await reader.read();
    await wait();
    await reader.cancel(...(reason as [unknown?]));
    await wait();
    console.log(name, kind, events.join(), stream.destroyed, (stream.errored as Error | null)?.name);
  }
}
// Nobody listens: the error is no uncaught one.
const quiet = new Readable({ read() {} });
await Readable.toWeb(quiet).getReader().cancel();
await wait();
console.log("quiet", quiet.errored?.name);
