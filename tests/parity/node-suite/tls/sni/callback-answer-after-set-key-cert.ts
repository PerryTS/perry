import { readFileSync } from "node:fs";
import tls from "node:tls";

// An SNICallback that calls setKeyCert and answers with a context: the answer
// comes later, so it counts, unless it has no certificate.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const api: any = tls.createSecureContext({ key, cert: read("api-local-cert") });
const own: any = tls.createSecureContext({ key, cert: read("localhost-cert") });
const cases: [string, any, any][] = [
  ["context", own, api], ["null", api, null], ["empty", api, tls.createSecureContext()],
];
for (const [label, first, chosen] of cases) {
  for (const asksProtocol of [false, true]) {
    for (const maxVersion of ["TLSv1.2", "TLSv1.3"] as const) {
      const options: any = {
        key, cert: read("localhost-cert"),
        SNICallback(this: any, _name: string, answer: any) {
          this.setKeyCert(first);
          answer(null, chosen);
        },
      };
      if (asksProtocol) options.ALPNCallback = ({ protocols }: any) => protocols[0];
      const server = tls.createServer(options);
      server.on("tlsClientError", () => {});
      await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
      const served = await new Promise((done) => {
        const client = tls.connect({
          host: "127.0.0.1", port: (server.address() as any).port, servername: "x.test",
          maxVersion, rejectUnauthorized: false, ALPNProtocols: ["h2"],
        }, () => {
          done((client.getPeerCertificate() as any).subject?.CN);
          client.destroy();
        });
        client.on("error", (error: any) => done(error.code));
      });
      console.log(label, asksProtocol, maxVersion, served);
      server.close();
    }
  }
}
