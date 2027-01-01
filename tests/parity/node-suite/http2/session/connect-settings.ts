import http2 from "node:http2";
import net from "node:net";

// The settings of http2.connect() are in the first SETTINGS frame, and hold
// once the server acknowledges them.
const names = ["headerTableSize", "enablePush", "initialWindowSize", "maxFrameSize", "maxConcurrentStreams", "maxHeaderListSize"];
const shown = (settings: any) => names.map((name) => settings[name]).join(" ") + " " + JSON.stringify(settings.customSettings);

const own: any = new Error("own error of the program");
own.code = "OWN";

async function run(name: string, options: any, later?: http2.Settings) {
  const sent: string[] = [];
  const server = net.createServer((socket) => {
    let input = Buffer.alloc(0);
    let skip = 24;
    socket.on("error", () => {});
    socket.write(Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]));
    socket.on("data", (data: Buffer) => {
      input = Buffer.concat([input, data]);
      if (input.length < skip) return;
      input = input.subarray(skip);
      skip = 0;
      while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
        const end = 9 + input.readUIntBE(0, 3);
        if (input[3] === 4 && input[4] === 0) {
          const entries: string[] = [];
          for (let at = 9; at < end; at += 6) entries.push(`${input.readUInt16BE(at)}=${input.readUInt32BE(at + 2)}`);
          sent.push(`[${entries.join()}]`);
          socket.write(Buffer.from([0, 0, 0, 4, 1, 0, 0, 0, 0]));
        }
        input = input.subarray(end);
      }
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  console.log(`-- ${name}`);
  const client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`, options);
  console.log("at once", JSON.stringify(client.localSettings), JSON.stringify(client.remoteSettings), client.pendingSettingsAck);
  const over = new Promise<void>((done) => client.on("close", () => done()));
  const told = new Promise<void>((done) => client.once("localSettings", (settings) => (console.log("told", shown(settings)), done())));
  client.on("error", (error: any) => console.log("error", error.name, error.code, error.message, error === own, client.destroyed));
  const request = client.request({ ":path": "/" });
  request.on("error", (error: any) => console.log("request", error.code, error.message));
  await Promise.race([told, over]);
  if (!client.destroyed) {
    console.log("then", shown(client.localSettings), client.pendingSettingsAck);
    if (later) {
      await new Promise<void>((done) => client.settings(later, () => done()));
      console.log("after another", shown(client.localSettings));
    }
    request.removeAllListeners("error");
    request.on("error", () => {});
    client.destroy();
  }
  await over;
  console.log("sent", sent.join(" "));
  server.close();
}

await run("none", undefined);
await run("some", { settings: { initialWindowSize: 1000, enablePush: false, maxConcurrentStreams: 7 } }, { headerTableSize: 100 });
await run("not an object", { settings: 5 });
await run("a size out of range", { settings: { initialWindowSize: -1 } });
await run("a wrong type", { settings: { enablePush: 5 } });
await run("a small header list", { settings: { maxHeaderListSize: 1000 } }, { maxHeaderSize: 2000 });
await run("custom settings", { settings: { customSettings: { 9999: 301, 9000: 2 } } }, { customSettings: { 9001: 7 } });
let reads = 0;
await run("a getter", { settings: { get initialWindowSize() { return 1000 + reads++; } } });
await run("a getter that throws", { settings: { get initialWindowSize(): number { throw own; } } });

const server = http2.createServer().listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
  client.on("connect", () => {
    for (const wrong of [{ initialWindowSize: -1 }, { enablePush: 1 }, { maxFrameSize: 1 }, null, 5]) {
      try {
        client.settings(wrong as any);
        console.log("taken");
      } catch (error: any) {
        console.log(error.name, error.code, error.message);
      }
    }
    client.close();
    server.close();
  });
});
