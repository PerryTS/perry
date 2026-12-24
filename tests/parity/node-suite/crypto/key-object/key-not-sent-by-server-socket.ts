// The accepted socket of a net and of a TLS server refuses a KeyObject as a
// chunk of write() and end(): no byte of the key reaches the client.
import * as crypto from "node:crypto";
import * as net from "node:net";
import * as tls from "node:tls";

const cert = `-----BEGIN CERTIFICATE-----
MIIBXjCCAQSgAwIBAgIUJ7mPRNBudfNCMAxB54Fr8JdN0RgwCgYIKoZIzj0EAwIw
FDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIyNDEyNTgyNVoYDzIxMjYxMTMw
MTI1ODI1WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjO
PQMBBwNCAAQa5jGz93UB/Fguj1TyBM5/wi+EYAheoJ/wDVUxWYvPjTwYz7mTzuGF
XbM1t0cy9N9LvBEKa8SyTqhfc0IOFk1pozIwMDAdBgNVHQ4EFgQUP+5LSDEjBj8O
6Kd7dZWHr25UldEwDwYDVR0TAQH/BAUwAwEB/zAKBggqhkjOPQQDAgNIADBFAiAZ
GCd6NFoQK3L2aZmwmGcqhDdXdvEeFA1mQFO3yyok6AIhALFMJ7aX4m57ZXGTusPo
q2CETtycrqz1y8HcBEqk2v7C
-----END CERTIFICATE-----`;
const key = `-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgy+qS0jZtC+yksP62
9D2+X4AYGZ3wDQYo+M8KRzlQnLyhRANCAAQa5jGz93UB/Fguj1TyBM5/wi+EYAhe
oJ/wDVUxWYvPjTwYz7mTzuGFXbM1t0cy9N9LvBEKa8SyTqhfc0IOFk1p
-----END PRIVATE KEY-----`;
const keys: [string, unknown][] = [
  ["private", crypto.generateKeyPairSync("ed25519").privateKey],
  ["secret", crypto.createSecretKey(Buffer.from("secret bytes"))],
];

const serve = (label: string) => (socket: any) => {
  for (const [kind, value] of keys) {
    for (const method of ["write", "end"]) {
      try {
        socket[method](value);
        console.log(label, method, kind, "accepted");
      } catch (error: any) {
        console.log(label, method, kind, error.name, error.code, error.message.split(" Received")[0]);
      }
    }
  }
  socket.write("text ");
  socket.end(Buffer.from("bytes"));
};
function run(label: string, server: any, connect: (port: number) => any): Promise<void> {
  return new Promise((done) => {
    server.listen(0, "127.0.0.1", () => {
      const client = connect(server.address().port);
      let received = "";
      client.on("data", (data: Buffer) => {
        received += data.toString();
      });
      client.on("close", () => {
        console.log(label, "received", JSON.stringify(received));
        server.close(() => done());
      });
    });
  });
}

await run("net", net.createServer(serve("net")), (port) => net.connect(port, "127.0.0.1"));
await run("tls", tls.createServer({ key, cert }, serve("tls")), (port) =>
  tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }),
);
