import http2 from "node:http2";
import https from "node:https";

// Both check SNICallback as tls.createServer does.
for (const [name, create] of [["https", https.createServer], ["http2", http2.createSecureServer]] as [string, any][]) {
  for (const SNICallback of [undefined, null, 0, "", () => {}, class {}, 1, "text", {}, true]) {
    try {
      create({ SNICallback });
      console.log(name, typeof SNICallback, "accepted");
    } catch (error: any) {
      console.log(name, error.name, error.code, error.message);
    }
  }
}
