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
// A child's stdout and a socket: a stream that ended stays without an error.
const { spawn } = await import("node:child_process");
const { createServer, connect } = await import("node:net");
const until = async (done: () => boolean) => {
  for (let i = 0; i < 400 && !done(); i++) await wait();
};
for (const [state, script] of [["active", "printf x; exec sleep 5"], ["ended", "printf x"]]) {
  for (const [kind, reason] of reasons) {
    const child = spawn("/bin/sh", ["-c", script]);
    const events: string[] = [];
    child.stdout.on("error", (error: any) => events.push(`error ${error?.name ?? error} ${error?.code}`));
    child.stdout.on("close", () => events.push("close"));
    const reader = Readable.toWeb(child.stdout).getReader();
    await reader.read();
    if (state === "ended") {
      await reader.read();
      await until(() => events.length > 0);
    }
    await reader.cancel(...(reason as [unknown?]));
    await until(() => events.includes("close"));
    console.log("stdout", state, kind, events.join(), child.stdout.destroyed, (child.stdout.errored as Error | null)?.name);
    child.kill();
  }
}
// Nobody listens here either.
{
  const child = spawn("/bin/sh", ["-c", "printf x; exec sleep 5"]);
  const reader = Readable.toWeb(child.stdout).getReader();
  await reader.read();
  await reader.cancel();
  await until(() => child.stdout.destroyed);
  console.log("quiet stdout", (child.stdout.errored as Error | null)?.name);
  child.kill();
}
{
  const server = createServer((peer) => {
    peer.on("error", () => {});
    peer.write("x");
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const socket = connect((server.address() as { port: number }).port, "127.0.0.1");
  const reader = Readable.toWeb(socket).getReader();
  await reader.read();
  await reader.cancel();
  await until(() => socket.destroyed);
  console.log("socket", ((socket as any).errored as Error | null)?.name);
  server.close();
}
