import * as http2 from "node:http2";

// The write through a key of the namespace makes every other use of it a
// value, as does each alias below.
const headers: any = { ":path": "/", "x-a": "b" };
headers[http2.sensitiveHeaders] = ["x-a"];
const { connect, getDefaultSettings, getPackedSettings, getUnpackedSettings } = http2;
console.log(JSON.stringify(getDefaultSettings()));
const packed = getPackedSettings({ maxConcurrentStreams: 7, enablePush: false });
console.log(packed.toString("hex"), JSON.stringify(getUnpackedSettings(packed)));
try {
  getPackedSettings({ initialWindowSize: -1 });
} catch (error: any) {
  console.log(error.code);
}

const server = http2.createServer((request, response) => response.end(String(request.headers["x-a"])));
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
const origin = `http://127.0.0.1:${(server.address() as any).port}`;
for (const [name, open] of [
  ["namespace", (listener: () => void) => http2.connect(origin, listener)],
  ["alias", (listener: () => void) => connect(origin, {}, listener)],
] as const) {
  let client: http2.ClientHttp2Session;
  await new Promise<void>((connected) => (client = open(connected)));
  const stream = client!.request(headers);
  let text = "";
  stream.setEncoding("utf8");
  stream.on("data", (data) => (text += data));
  await new Promise<void>((end) => stream.on("end", () => end()));
  console.log(name, text);
  await new Promise<void>((closed) => client.close(() => closed()));
}
server.close();
