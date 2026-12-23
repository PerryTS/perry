import http2 from "node:http2";

// A bad argument throws what Node throws, and leaves the stream as it was.
const attempt = (name: string, call: () => unknown, self?: unknown) => {
  try {
    const value = call();
    console.log(" ", name, value === self ? "this" : value);
  } catch (error: any) {
    console.log(" ", name, error.name, error.code, error.message);
  }
};
const codes: any[] = [-1, 1.5, 2 ** 32, 2 ** 40, NaN, Infinity, "x", "8", null, {}, true];
const functions: any[] = [null, 1, "f", {}];
const encodings: any[] = ["nope", 5, {}];
const answer = (stream: any) => {
  stream.respond();
  stream.end("ok");
};
const cases: Record<string, (stream: any) => void> = {
  close: (stream) => {
    for (const code of codes) attempt("close", () => stream.close(code), stream);
    for (const callback of functions) attempt("close callback", () => stream.close(0, callback), stream);
    console.log(" ", stream.closed, stream.rstCode);
    answer(stream);
  },
  closed: (stream) => {
    attempt("close", () => stream.close(2 ** 31, () => console.log("  callback", stream.rstCode)), stream);
    attempt("again", () => stream.close(-1), stream);
    attempt("again", () => stream.close(3), stream);
    stream.on("error", (error: any) => console.log(" ", error.code, error.message));
  },
  listeners: (stream) => {
    for (const method of ["on", "addListener", "once", "prependOnceListener", "off", "removeListener"]) {
      for (const listener of [undefined, ...functions]) attempt(method, () => stream[method]("x", listener), stream);
      attempt(method, () => stream[method]("end", () => {}), stream);
    }
    answer(stream);
  },
  encodings: (stream) => {
    for (const encoding of encodings) {
      attempt("setEncoding", () => stream.setEncoding(encoding), stream);
      attempt("write", () => stream.write("x", encoding), stream);
    }
    attempt("default", () => stream.setEncoding(), stream);
    stream.on("data", (chunk: any) => console.log(" ", typeof chunk, chunk));
    stream.on("end", () => answer(stream));
  },
  chunks: (stream) => {
    for (const chunk of [undefined, null, 1, true, {}, [], new ArrayBuffer(2)] as any[]) {
      attempt("write", () => stream.write(chunk), stream);
    }
    attempt("end", () => stream.end({}), stream);
    stream.end(new Uint16Array([0x4241]));
  },
  destroy: (stream) => {
    stream.on("error", (error: any) => console.log("  error", error));
    attempt("destroy", () => stream.destroy(0), stream);
  },
  trailers: (stream) => {
    attempt("sendTrailers", () => stream.sendTrailers({}), stream);
    answer(stream);
  },
};
const server = http2.createServer().on("stream", (stream: any, headers: any) => {
  stream.on("close", () => console.log("  close", stream.rstCode));
  cases[headers[":path"].slice(1)](stream);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
for (const name of Object.keys(cases)) {
  console.log(name);
  const text = await new Promise((resolve) => {
    const request = client.request({ ":path": "/" + name, ":method": "POST" });
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("error", () => {});
    request.on("close", () => setTimeout(resolve, 5, body));
    request.end("body");
  });
  console.log("  answer", JSON.stringify(text));
}
client.close();
server.close();
