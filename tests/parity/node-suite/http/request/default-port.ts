import * as http from "node:http";
import * as https from "node:https";

// The port a request goes to shows in the refused connection's error.
function outcome(label: string, create: () => http.ClientRequest) {
  return new Promise<void>((resolve) => {
    const req = create();
    req.on("error", (error: any) => {
      console.log(label, error.code, error.port);
      resolve();
    });
    req.end();
  });
}

const host = "127.0.0.1";
for (const [module, name, own] of [[http, "http", 80], [https, "https", 443]] as any) {
  const agent = new module.Agent({ defaultPort: 9 });
  const at = (port: string) => `${name}://${host}${port}/`;
  await outcome(`${name} options, own port:`, () => module.request({ agent, host, port: own }));
  await outcome(`${name} options, own port as text:`, () => module.request({ agent, host, port: `${own}` }));
  await outcome(`${name} options, no port:`, () => module.request({ agent, host }));
  await outcome(`${name} options, port 0:`, () => module.request({ agent, host, port: 0 }));
  await outcome(`${name} options, agent's port:`, () => module.request({ agent, host, port: 9 }));
  await outcome(`${name} options.defaultPort:`, () => module.request({ agent, host, defaultPort: 7 }));
  await outcome(`${name} URL, own port:`, () => module.request(at(`:${own}`), { agent }));
  await outcome(`${name} URL, other port:`, () => module.request(at(":7"), { agent }));
  await outcome(`${name} URL, no port:`, () => module.request(at(""), { agent }));
  await outcome(`${name} URL object, own port:`, () => module.request(new URL(at(`:${own}`)), { agent }));
  await outcome(`${name} URL object, other port:`, () => module.request(new URL(at(":7")), { agent }));
  await outcome(`${name} URL and options port:`, () => module.request(at(":7"), { agent, port: own }));
  await outcome(`${name} usual agent, own port:`, () => module.request({ host, port: own }));
  await outcome(`${name} usual agent, URL:`, () => module.request(at("")));
  agent.destroy();
}
