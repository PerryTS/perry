import * as http2 from "node:http2";
import * as net from "node:net";

// A refused connect without a top-level await: the error of a queued request,
// the session's 'error', its 'close', and only then an immediate that the
// 'error' listener queued.
const probe = net.createServer();
probe.listen(0, "127.0.0.1", () => {
  const { port } = probe.address() as net.AddressInfo;
  probe.close(() => {
    const client = http2.connect(`http://127.0.0.1:${port}`);
    client.on("error", (error: any) => {
      console.log("session error", error.code);
      client.destroy();
      setImmediate(() => console.log("immediate"));
    });
    client.on("close", () => console.log("session close"));
    client.request({ ":path": "/" }).on("error", (error: any) => console.log("stream error", error.code));
  });
});
