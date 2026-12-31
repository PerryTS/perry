import http2 from "node:http2";

// A server names no limit of streams unless the program does.
async function run(streams: number, options: http2.ServerOptions) {
  const server = http2.createServer(options);
  const held: http2.ServerHttp2Stream[] = [];
  server.on("stream", (stream) => {
    held.push(stream);
    if (held.length < streams) return;
    for (const one of held) {
      one.respond({ ":status": 200 });
      one.end("ok");
    }
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  await new Promise<void>((done) => client.once("remoteSettings", () => done()));
  console.log(client.remoteSettings.maxConcurrentStreams, client.localSettings.maxConcurrentStreams);
  const one = () =>
    new Promise<string>((done) => {
      const stream = client.request({ ":path": "/" });
      let text = "";
      stream.setEncoding("utf8");
      stream.on("data", (data) => (text += data));
      stream.on("error", (error: any) => done(error.code));
      stream.on("end", () => done(text));
    });
  const answers = await Promise.all(Array.from({ length: streams }, one));
  console.log(streams, held.length, [...new Set(answers)].join());
  await new Promise<void>((closed) => client.close(() => closed()));
  await new Promise<void>((closed) => server.close(() => closed()));
}

await run(100, {});
await run(1000, {});
await run(150, { settings: { maxConcurrentStreams: 200 } });
