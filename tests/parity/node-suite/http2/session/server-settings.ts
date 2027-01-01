import http2 from "node:http2";
import net from "node:net";
import { inspect } from "node:util";
// The settings of a server: when a wrong one is refused, and what its sessions
// tell of them before and after the client acknowledged them.
const attempt = (what: () => unknown) => {
  try { return String(what()); } catch (error: any) { return `${error.name} ${error.code} ${error.message}`; }
};
const log = (...args: unknown[]) => console.log(...args);
for (const settings of [null, undefined, 3, "a", {}, { maxFrameSize: 1 }]) log("create", inspect(settings), attempt(() => typeof http2.createServer({ settings } as any)));
const idle: any = http2.createServer();
for (const settings of [undefined, null, 3, {}, { maxFrameSize: 1 }, { enablePush: 1 }, {customSettings:{1:2}}]) log("update", inspect(settings), attempt(() => idle.updateSettings(settings)));

async function exchange(name: string, settings: any) {
  const lines: string[] = [];
  const say = (line: string) => lines.push(line);
  const server: any = http2.createServer({ settings });
  // Node tells of its half-made session too.
  const uncaught = (error: any) => error.code !== "ERR_HTTP2_SESSION_ERROR" && say(`uncaught ${error.name} ${error.code} ${error.message}`);
  process.on("uncaughtException", uncaught);
  server.on("session", (session: any) => {
    say(`session ${session.connecting}`);
    session.on("connect", (...args: any[]) => say(`server connect ${args[0] === session} ${args[1] === session.socket} ${args[1]?.constructor.name} ${args.length}`));
    session.on("localSettings", (local: any) => say(`server localSettings ${JSON.stringify(local)}`));
    session.on("remoteSettings", (remote: any) => say(`server remoteSettings ${JSON.stringify(remote)}`));
    say(`server local now ${JSON.stringify(session.localSettings)}`);
  });
  server.on("sessionError", (e: any) => say(`sessionError ${e.code}`));
  server.on("stream", (stream: any) => { stream.respond(); stream.end("x"); say(`in stream ${JSON.stringify(stream.session.localSettings)}`); });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client: any = http2.connect(`http://127.0.0.1:${server.address().port}`);
  client.on("error", () => {});
  // Node gives a client in the process of its server the custom ones too.
  client.on("remoteSettings", ({ customSettings, ...remote }: any) => say(`client remoteSettings ${JSON.stringify(remote)}`));
  const request = client.request({ ":path": "/" });
  request.on("error", () => {});
  request.resume();
  await new Promise<void>((done) => request.on("close", () => done()));
  await new Promise<void>((done) => setTimeout(done, 30));
  client.close();
  await new Promise<void>((done) => server.close(() => done()));
  process.removeListener("uncaughtException", uncaught);
  log(name); for (const l of lines.sort()) log("  ", l);
}
await exchange("none", undefined);
await exchange("custom", { customSettings: { 20: 5, 21: 6 }, maxConcurrentStreams: 7, enablePush: false });
await exchange("wrong size", { maxFrameSize: 1 });
await exchange("wrong push", { enablePush: 2 });
await exchange("wrong custom", { customSettings: { 20: -1 } });

// The frame on the wire.
const sender: any = http2.createServer({ settings: { customSettings: { 20: 5, 21: 6 }, maxConcurrentStreams: 7 } } as any);
sender.listen(0, "127.0.0.1", () => {
  const socket = net.connect(sender.address().port, "127.0.0.1", () => {
    socket.write("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
    socket.write(Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]));
  });
  let got = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    got = Buffer.concat([got, data]);
    if (got.length < 9 || got.length < 9 + got.readUIntBE(0, 3)) return;
    log(got.subarray(0, 9 + got.readUIntBE(0, 3)).toString("hex"));
    socket.removeAllListeners("data");
    socket.destroy();
    sender.close();
  });
});
