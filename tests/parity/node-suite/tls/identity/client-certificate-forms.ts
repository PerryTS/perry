import * as tls from "node:tls";
import * as https from "node:https";
import { readFileSync } from "node:fs";
import { ecdsa } from "../fixtures/ecdsa-pair.js";

// The forms a client may give its certificate in: the server says which one it got.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}`, import.meta.url));
const key = read("localhost-key.pem");
const cert = read("localhost-cert.pem");
const locked = read("client-encrypted-key.pem");
const pfx = read("client-identity.pfx");
const passphrase = "secret";

const forms: Record<string, tls.SecureContextOptions> = {
  none: {},
  pair: { key, cert },
  arrays: { key: [key], cert: [cert] },
  "two types": { key: [ecdsa, key], cert: [ecdsa, cert] },
  "{ pem }": { key: [{ pem: key }], cert },
  "passphrase": { key: locked, cert, passphrase },
  "{ pem, passphrase }": { key: [{ pem: locked, passphrase }], cert, passphrase: "other" },
  pfx: { pfx, passphrase },
  "pfx with a version": { pfx, passphrase, maxVersion: "TLSv1.2" },
  "{ buf, passphrase }": { pfx: [{ buf: pfx, passphrase }] },
};

const server = https.createServer(
  { key, cert, requestCert: true, rejectUnauthorized: false },
  (request, response) => {
    const socket = request.socket as tls.TLSSocket;
    response.end(`${socket.getPeerCertificate().subject?.CN} ${socket.getProtocol()}`);
  },
);
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as { port: number };
  const target = { host: "127.0.0.1", port, rejectUnauthorized: false };

  const overTls = (options: tls.ConnectionOptions) => new Promise((done) => {
    const socket = tls.connect({ ...target, ...options }, () =>
      socket.write("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"));
    let text = "";
    socket.on("data", (chunk) => (text += chunk));
    socket.on("error", (error) => done(error));
    socket.on("end", () => done(text.match(/(\S+) TLSv1\.\d/)?.[0]));
  });
  const overHttps = (options: https.RequestOptions) => new Promise((done) => {
    https.get({ ...target, ...options }, (response) => {
      let text = "";
      response.on("data", (chunk) => (text += chunk));
      response.on("end", () => done(text));
    }).on("error", done);
  });

  for (const [name, form] of Object.entries(forms)) {
    const agent = new https.Agent(form);
    console.log(`${name}:`, await overTls(form), "|",
      await overTls({ secureContext: tls.createSecureContext(form) }), "|",
      await overHttps(form), "|", await overHttps({ agent }));
    agent.destroy();
  }
  server.close();

  // A server takes the same forms.
  for (const name of ["passphrase", "pfx"]) {
    const other = tls.createServer(forms[name], (socket) => socket.end());
    await new Promise<void>((done) => other.listen(0, "127.0.0.1", done));
    const { port } = other.address() as { port: number };
    await new Promise<void>((done) => {
      const socket = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }, () => {
        console.log("served with", name, socket.getPeerCertificate().subject.CN);
        socket.destroy();
        other.close(() => done());
      });
    });
  }
});

const attempt = (name: string, options: any) => {
  try {
    tls.connect({ port: 1, ...options }).on("error", () => {}).destroy();
    console.log(name, "connects");
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
attempt("wrong passphrase", { key: locked, cert, passphrase: "other" });
attempt("no passphrase", { key: locked, cert });
attempt("wrong pfx passphrase", { pfx, passphrase: "other" });
attempt("pfx of a wrong type", { pfx: [42] });
attempt("pfx of another format", { pfx: "text" });
