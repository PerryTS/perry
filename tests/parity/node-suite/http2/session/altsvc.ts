// A server announces another service with ALTSVC, and the client is told of it.
// Only a client that knows who the server is believes its ORIGIN.
import * as http2 from "node:http2";

const server = http2.createServer();
server.on("stream", (stream: any) => {
  stream.session.altsvc('h2=":8443"', stream.id);
  stream.respond();
  stream.end("ok");
});
server.on("session", (session: any) => {
  const attempt = (...args: unknown[]) => {
    try {
      console.log(String(args[1]), session.altsvc(...args));
    } catch (e: any) {
      console.log(String(args[1]), e.name, e.code, e.message);
    }
  };
  attempt('h2=":8000"', "https://example.org:111/this");
  attempt('h2=":8001"', new URL("https://example.org/that"));
  attempt("h2", { origin: "https://other.example" });
  attempt("h2", 0);
  attempt("h2", 1.5);
  attempt("h2", "not a url");
  attempt("h2", "data:text/plain,x");
  attempt("h2", true);
  attempt(5, "https://example.org");
  attempt("a\nb", "https://example.org");
  attempt("x".repeat(16382), "https://example.org");
  for (const origin of ["https://example.org/a", "not a url", "data:text/plain,x", 5, "https://" + "x".repeat(16382)]) {
    try {
      console.log("origin", session.origin(origin));
    } catch (e: any) {
      console.log("origin", e.name, e.code, e.message);
    }
  }
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
client.on("altsvc", (alt, origin, stream) => console.log("altsvc", alt, JSON.stringify(origin), stream));
client.on("origin", () => console.log("never without TLS"));
const request = client.request();
request.resume();
await new Promise<void>((done) => request.on("close", done));
client.close();
await new Promise<void>((done) => server.close(() => done()));
