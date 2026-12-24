import * as tls from "node:tls";
import * as https from "node:https";
import { readFileSync } from "node:fs";

// An option that Perry cannot honour throws. Node takes most of these.

const crl = "-----BEGIN X509 CRL-----\n-----END X509 CRL-----\n";
const options: Record<string, any> = {
  crl: { crl },
  "crl in an array": { crl: [crl] },
  "no crl": { crl: [] },
  "crl of a context": { secureContext: tls.createSecureContext({ crl }) },
  pskCallback: { pskCallback: () => null },
  "pskCallback of a wrong type": { pskCallback: 1 },
  clientCertEngine: { clientCertEngine: "engine" },
  "security level": { ciphers: "DEFAULT@SECLEVEL=3" },
  "signature": { sigalgs: "ed448" },
  curve: { ecdhCurve: "P-521" },
};
for (const [name, given] of Object.entries(options)) {
  for (const [api, open] of Object.entries({ tls: tls.connect, https: https.get } as any)) {
    try {
      (open as any)({ port: 1, host: "127.0.0.1", ...given }).on("error", () => {}).destroy();
      console.log(api, name, "ok");
    } catch (error: any) {
      console.log(api, name, error.code, error.message);
    }
  }
}
