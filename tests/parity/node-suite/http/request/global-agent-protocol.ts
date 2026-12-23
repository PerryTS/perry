import http from "node:http";
import https from "node:https";

// A request that names no protocol takes that of the module's current
// globalAgent, whatever agent it brings.
function check(label: string, create: () => http.ClientRequest) {
  return new Promise<void>((resolve) => {
    try {
      const request = create();
      request.on("error", (error: any) => {
        console.log(label, request.protocol, error.code, error.port);
        resolve();
      });
      request.end();
    } catch (error: any) {
      console.log(label, error.code, error.message);
      resolve();
    }
  });
}

const host = "127.0.0.1";
const own = http.globalAgent;
const plain = new http.Agent();
const secure = new https.Agent({ defaultPort: 9 } as any);
await check("http global, https agent:", () => http.request({ agent: secure, host }));
for (const agent of [secure, https.globalAgent]) {
  http.globalAgent = agent;
  await check("https global:", () => http.request({ host }));
  await check("https global, http agent:", () => http.request({ agent: plain, host }));
  await check("https global, https agent:", () => http.request({ agent: secure, host }));
  await check("https global, http named:", () => http.request({ protocol: "http:", host }));
}
http.globalAgent = own;
await check("http global again:", () => http.request({ host }));
