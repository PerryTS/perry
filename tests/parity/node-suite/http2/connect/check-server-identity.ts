import http2 from "node:http2";
import { readFileSync } from "node:fs";

const fixtures = new URL("../../tls/fixtures/", import.meta.url);
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const server = http2.createSecureServer({ key, cert });
let served = 0;
server.on("stream", (stream) => {
  served++;
  stream.respond({ ":status": 200 });
  stream.end("body");
});
server.on("sessionError", () => {});
await new Promise<void>((resolve) => server.listen(0, resolve));
const url = `https://localhost:${(server.address() as any).port}`;

function open(options: any, log: string[]) {
  try {
    return http2.connect(url, options);
  } catch (error: any) {
    log.push(`throws ${error.code} ${error.message}`);
  }
}

async function connect(name: string, options: any) {
  const log: string[] = [];
  const before = served;
  await new Promise<void>((resolve) => {
    const session = open(options, log);
    if (!session) return resolve();
    session.on("connect", () => log.push("connect"));
    session.on("error", (error: any) => log.push(`error ${error?.code} ${error?.message ?? error}`));
    session.on("close", resolve);
    const request = session.request({ ":path": "/" });
    request.on("response", () => log.push("response"));
    request.on("error", (error: any) => log.push(`request ${error.code} ${error.message}`));
    request.resume();
    request.on("close", () => session.close());
  });
  // Node adds advice about its own flags to some messages.
  const plain = log.map((line) => line.replace(/; if the root CA is installed[^)]*/, ""));
  console.log(name, plain, "served", served - before);
}

const ask = (answer: () => any) => (host: string, peer: any) => {
  console.log("asked", host, peer.subject.CN, peer.raw.length > 0, peer.issuerCertificate === peer);
  return answer();
};
const pin = Object.assign(new Error("pin does not match"), { code: "EPIN" });

await connect("accepted", { ca: cert, checkServerIdentity: ask(() => undefined) });
await connect("refused", { ca: cert, checkServerIdentity: ask(() => pin) });
await connect("refused with a text", { ca: cert, checkServerIdentity: ask(() => "text") });
await connect("falsy answer", { ca: cert, checkServerIdentity: ask(() => 0) });
await connect("another name, accepted", {
  ca: cert,
  servername: "other.test",
  checkServerIdentity: ask(() => undefined),
});
await connect("another name, not asked", { ca: cert, servername: "other.test" });
await connect("not trusted", { ca: [], checkServerIdentity: ask(() => undefined) });
await connect("not trusted, let in", {
  ca: [],
  rejectUnauthorized: false,
  checkServerIdentity: ask(() => pin),
});
await connect("refused, let in", {
  ca: cert,
  rejectUnauthorized: false,
  checkServerIdentity: ask(() => pin),
});
for (const checkServerIdentity of [undefined, null, 1]) {
  await connect("no function", { ca: cert, checkServerIdentity });
}
const inherited = Object.create({ checkServerIdentity: ask(() => pin) });
await connect("inherited", Object.assign(inherited, { ca: cert }));

process.once("uncaughtException", (error) => {
  console.log("uncaught", error.message, "served", served);
  process.exit(0);
});
http2
  .connect(url, {
    ca: cert,
    checkServerIdentity: () => {
      throw new Error("thrown");
    },
  })
  .on("error", () => {})
  .request({ ":path": "/" })
  .on("error", () => {});
