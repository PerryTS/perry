import * as tls from "node:tls";
import * as https from "node:https";
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";

// What a client trusts, and what the error for another host's certificate says.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const key = read("localhost-key");
const cert = read("localhost-cert");

const attempt = (name: string, run: () => any) => {
  try {
    run()?.on("error", () => {}).destroy();
    console.log(name, "ok");
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
for (const ca of [1, {}, [0], [null, cert], [[cert]], [], null, new ArrayBuffer(2)] as any[]) {
  attempt("context", () => void tls.createSecureContext({ ca }));
  attempt("connect", () => tls.connect({ port: 1, ca }));
  attempt("https", () => https.get({ port: 1, ca }));
}
attempt("key", () => void tls.createSecureContext({ key: { pem: key } as any }));
attempt("key", () => void tls.createSecureContext({ key: [{ pem: 1 }] as any }));
attempt("cert", () => void tls.createSecureContext({ cert: [1] as any }));
attempt("crl", () => void tls.createSecureContext({ crl: 1 as any }));

const server = http2.createSecureServer({ key, cert, allowHTTP1: true }, (_, response) => response.end("ok"));
server.on("sessionError", () => {});
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as { port: number };
  const target = { host: "127.0.0.1", port, ca: cert, servername: "other.test" };
  const show = (name: string, error: any) =>
    console.log(name, error.code, error.reason, error.host, error.cert?.subject?.CN, error.message);
  await new Promise<void>((done) => {
    tls.connect(target).on("error", (error) => done(show("tls", error)));
  });
  await new Promise<void>((done) => {
    https.get(target).on("error", (error) => done(show("https", error)));
  });
  await new Promise<void>((done) => {
    http2.connect(`https://127.0.0.1:${port}`, { ca: cert, servername: "other.test" })
      .on("error", (error) => done(show("http2", error)));
  });
  const get = () => new Promise((done) => {
    https.get({ host: "127.0.0.1", port, servername: "localhost", agent: false }, (response) => {
      response.resume();
      done(response.statusCode);
    }).on("error", (error: any) => done(error.code));
  });
  console.log("default CAs", await get());
  tls.setDefaultCACertificates([cert]);
  console.log("changed default CAs", await get());
  server.close();
});
