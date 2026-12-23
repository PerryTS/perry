import http2 from "node:http2";

// `write()` and `end()` of a server stream: every chunk reaches the client in
// its encoding, and a callback may go on with the answer.
const tryIt = (run: () => void) => {
  try {
    run();
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
};
const cases: Record<string, (stream: any) => void> = {
  "/end-callback": (stream) => stream.end(() => console.log("end callback")),
  "/end-data-callback": (stream) => stream.end("data", () => console.log("end callback")),
  "/encodings": (stream) => {
    stream.write("Yg==", "base64", () => console.log("write callback"));
    stream.write(new Uint8Array([99]));
    stream.end("6869", "hex", () => console.log("end callback"));
  },
  "/chained": (stream) => {
    stream.write("1", (error: unknown) => {
      console.log("first", error);
      stream.write("2", () => setTimeout(() => stream.end("3"), 5));
    });
  },
  "/large": (stream) => {
    console.log("below", stream.write(Buffer.alloc(200_000, "a"), () => stream.end()));
  },
  "/after-end": (stream) => {
    stream.on("error", (error: any) => console.log("error", error.code));
    stream.end("x");
    stream.write("y", (error: any) => console.log("callback", error.code));
  },
  "/invalid": (stream) => {
    tryIt(() => stream.write(null));
    tryIt(() => stream.write(5));
    tryIt(() => stream.write("a", "nope"));
    stream.end("ok");
  },
};
const server = http2.createServer();
server.on("stream", (stream: any, headers) => {
  stream.respond({ ":status": 200 });
  cases[headers[":path"] as string](stream);
});
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  for (const path of Object.keys(cases)) {
    await new Promise<void>((resolve) => {
      const request = client.request({ ":path": path });
      let text = "";
      request.on("data", (chunk) => (text += chunk));
      request.on("close", () => {
        console.log(path, text.length > 20 ? text.length : text);
        setTimeout(resolve, 10);
      });
      request.end();
    });
  }
  client.close();
  server.close();
});
