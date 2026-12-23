import http2 from "node:http2";

// Each acknowledgement runs the callback of its own SETTINGS or PING frame.
const server = http2.createServer();
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  client.on("remoteSettings", () => {
    setTimeout(() => {
      client.on("localSettings", (settings) => console.log("local", settings.maxConcurrentStreams));
      client.settings({ maxConcurrentStreams: 11 });
      client.settings({ maxConcurrentStreams: 22 }, (error, settings, duration) => {
        console.log("callback", error, settings.maxConcurrentStreams, typeof duration);
      });
      client.ping((error: any, duration: number, payload: Buffer) => {
        console.log("ping", error, typeof duration, payload.length);
      });
      setTimeout(() => {
        client.close();
        server.close();
      }, 60);
    }, 20);
  });
});
