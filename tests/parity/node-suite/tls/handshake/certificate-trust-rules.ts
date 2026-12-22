// Which certificates a client trusts and the code a refusal carries, where
// OpenSSL and webpki judge differently (#17559), on `tls.connect` and on an
// HTTPS request. Certificates: fixtures/trust-certs.sh, fixtures/cause-certs.sh.
import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(`${name}.pem`, fixture), "utf8");
const key = read("localhost-key");
const ca = read("trust-ca");
const intermediate = read("trust-intermediate");
const expired = read("trust-intermediate-expired");
const noSign = read("trust-intermediate-no-sign");
const byIntermediate = read("trust-leaf-by-intermediate");
const cnOnly = read("trust-leaf-cn-only");
const caLeaf = read("trust-leaf-ca");
const clientOnly = read("cause-leaf-client-only");
const causeCa = read("cause-ca");
const unreadable = read("trust-leaf-unreadable-usage");
const v1 = read("trust-leaf-v1");
const accepts = () => undefined;
const refuses = () => Object.assign(new Error("refused"), { code: "E_REFUSED" });

const shapes: [string, string, any][] = [
  ["CN only", cnOnly, { ca }],
  ["CN only, other name", cnOnly, { ca, servername: "example.com" }],
  ["CN only, IP address", cnOnly, { ca, servername: "" }],
  ["version 1", v1, { ca }],
  ["version 1, other name", v1, { ca, servername: "example.com" }],
  ["version 1, unknown CA", v1, {}],
  ["CA:TRUE leaf by a trusted CA", caLeaf, { ca }],
  ["CA:TRUE leaf by a trusted CA, other name", caLeaf, { ca, servername: "example.com" }],
  ["CA:TRUE leaf by an unknown CA", caLeaf, {}],
  ["CA:TRUE leaf that may only sign", read("trust-leaf-ca-only-signs"), { ca }],
  ["CA:TRUE leaf in ca", caLeaf, { ca: caLeaf }],
  ["CA:TRUE leaf in ca, unreadable key usage", unreadable, { ca: unreadable }],
  ["serial numbers over 20 bytes", read("trust-leaf-long-serial"), { ca: read("trust-ca-long-serial") }],
  ["intermediate alone in ca", byIntermediate, { ca: intermediate }],
  ["intermediate alone in ca, also sent", byIntermediate + intermediate, { ca: intermediate }],
  ["intermediate and root in ca", byIntermediate, { ca: [intermediate, ca] }],
  ["intermediate sent, root in ca", byIntermediate + intermediate, { ca }],
  ["issuer without keyCertSign", byIntermediate + noSign, { ca }],
  ["issuer without keyCertSign in ca", byIntermediate, { ca: noSign + ca }],
  ["issuer without keyCertSign, unknown root", byIntermediate + noSign, {}],
  ["both intermediates sent", byIntermediate + noSign + intermediate, { ca }],
  ["expired intermediate", byIntermediate + expired, { ca }],
  ["expired intermediate, unknown root", byIntermediate + expired, {}],
  ["expired intermediate, untrusted root sent", byIntermediate + expired + ca, {}],
  ["expired intermediate alone in ca", byIntermediate, { ca: expired }],
  ["expired leaf, unknown CA", read("cause-leaf-expired"), {}],
  ["expired leaf, unknown CA sent", read("cause-leaf-expired") + causeCa, {}],
  ["client-only leaf, unknown CA", clientOnly, {}],
  ["client-only leaf, unknown CA sent", clientOnly + causeCa, {}],
  ["client-only leaf, trusted", clientOnly, { ca: causeCa }],
  ["no certificate in ca", cnOnly, { ca: "not a certificate" }],
  ["empty ca", cnOnly, { ca: "" }],
  ["no certificate and a CA in ca", cnOnly, { ca: ["not a certificate", ca] }],
  ["broken certificate in ca", cnOnly, { ca: ca.replace(/\n.{20}/, "\n!!!!") }],
  ["empty servername", byIntermediate + intermediate, { ca, servername: "" }],
  ["untrusted, callback refuses", byIntermediate + intermediate, { checkServerIdentity: refuses }],
  ["untrusted, callback accepts", byIntermediate + intermediate, { checkServerIdentity: accepts }],
  ["trusted, callback refuses", byIntermediate + intermediate, { ca, checkServerIdentity: refuses }],
];

const listen = (server: tls.Server | https.Server) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve((server.address() as any).port)),
  );
const state = (socket: any) => `${socket.authorized} ${socket.authorizationError}`;
const failure = (error: any) => `error ${error.code}`;

const viaTls = (options: any) => new Promise<string>((resolve) => {
  try {
    const socket = tls.connect(options, () => {
      resolve(state(socket));
      socket.destroy();
    });
    socket.on("error", (error) => resolve(failure(error)));
  } catch (error: any) {
    resolve(`throws ${error.code}`);
  }
});
const viaHttps = (options: any) => new Promise<string>((resolve) => {
  try {
    const request = https.get({ path: "/", agent: false, ...options }, (response) => {
      resolve(state(response.socket));
      response.resume();
    });
    request.on("error", (error) => resolve(failure(error)));
  } catch (error: any) {
    resolve(`throws ${error.code}`);
  }
});

for (const [label, cert, options] of shapes) {
  const servers = [
    tls.createServer({ key, cert }, (socket) => { socket.on("error", () => {}); socket.end(); }),
    https.createServer({ key, cert }, (_request, response) => response.end("ok")),
  ];
  const seen: string[] = [];
  for (const [server, connect] of [[servers[0], viaTls], [servers[1], viaHttps]] as [any, any][]) {
    server.on("tlsClientError", () => {});
    const base = { host: "127.0.0.1", port: await listen(server), servername: "localhost" };
    seen.push(await connect({ ...base, ...options }));
    seen.push(await connect({ ...base, rejectUnauthorized: false, ...options }));
    server.close();
  }
  console.log(`${label}: tls ${seen[0]}, permissive ${seen[1]}; https ${seen[2]}, permissive ${seen[3]}`);
}

// An Agent's TLS options win over the request's.
const server = https.createServer({ key, cert: byIntermediate + intermediate }, (_request, response) => response.end("ok"));
const port = await listen(server);
const refusal = (code: string) => () => Object.assign(new Error(code), { code });
const pairs: [string, any, any][] = [
  ["checkServerIdentity", { ca, checkServerIdentity: refusal("E_AGENT") }, { checkServerIdentity: refusal("E_REQUEST") }],
  ["accepting checkServerIdentity", { ca, checkServerIdentity: accepts }, { checkServerIdentity: refuses }],
  ["ca", { ca }, { ca: causeCa }],
  ["servername", { ca, servername: "localhost" }, { servername: "example.com" }],
  ["rejectUnauthorized", { rejectUnauthorized: true }, { rejectUnauthorized: false }],
];
for (const [label, ofAgent, ofRequest] of pairs) {
  const agent = new https.Agent(ofAgent);
  const base = { host: "127.0.0.1", port, agent, servername: "localhost" };
  console.log(`Agent and request ${label}:`, await viaHttps({ ...base, ...ofRequest }));
  agent.destroy();
}
server.close();
