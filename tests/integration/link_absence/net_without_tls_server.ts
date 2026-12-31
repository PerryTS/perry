// HWS absent: js_tls_check_server_identity|perry_runtime::tls::certificate::|rustls::crypto::ring::|webpki::der::|der::reader::|pkcs5::
// A plain socket reads through the same function as a TLS one. Only a TLS
// server asks SNICallback, whose answer is a context with keys and certificates.
import { createServer, connect } from "node:net";
const server = createServer(socket => { socket.on("data", chunk => { socket.end(`got ${chunk}`); }); });
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as { port: number };
  const client = connect(port, "127.0.0.1", () => client.write("hello"));
  client.on("data", chunk => console.log(String(chunk)));
  client.on("close", () => server.close());
});
