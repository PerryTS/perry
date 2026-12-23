import http2 from "node:http2";

// `write()` and `end()` of the compat response check the chunk and apply the
// encoding.
const chunks: any[] = [{}, [], 5, true, null, undefined, new ArrayBuffer(2), new Date(0), new Map(), new Uint8Array([65]), new Uint16Array([0x4241]), Buffer.from("q")];
const encodings: any[] = ["utf8", "hex", "base64", "nope", null, 5, {}];
const attempt = (name: string, call: () => unknown) => {
  try {
    call();
    console.log(" ", name, "ok");
  } catch (error: any) {
    console.log(" ", name, error.name, error.code, error.message);
  }
};
const server = http2.createServer((request, response: any) => {
  const [kind, index] = request.url.slice(1).split("/");
  response.on("finish", () => console.log("  finish"));
  if (kind === "chunk") {
    attempt("write", () => response.write(chunks[+index]));
  } else if (kind === "end") {
    attempt("end", () => response.end(chunks[+index]));
  } else {
    attempt("write", () => response.write("4142", encodings[+index], () => console.log("  written")));
    attempt("end", () => response.end("4344", encodings[+index], () => console.log("  ended")));
  }
  if (!response.writableEnded) response.end();
  else attempt("end again", () => response.end({}));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
for (const [kind, list] of [["chunk", chunks], ["end", chunks], ["encoding", encodings]] as [string, any[]][]) {
  for (const index of list.keys()) {
    const path = `/${kind}/${index}`;
    console.log(path);
    const text = await new Promise((resolve) => {
      const request = client.request({ ":path": path });
      const parts: Buffer[] = [];
      request.on("data", (chunk) => parts.push(chunk));
      request.on("close", () => setTimeout(resolve, 2, Buffer.concat(parts).toString("hex")));
    });
    console.log("  answer", text);
  }
}
client.close();
server.close();
