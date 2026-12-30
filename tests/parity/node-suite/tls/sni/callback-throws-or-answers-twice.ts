import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// What an SNICallback throws ends the client, a falsy value too. What a getter
// of its answer throws goes to the caller of the answer function, and the client
// waits on. A second answer is an error, from inside a getter as well.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const other: any = tls.createSecureContext({ key, cert: read("api-local-cert") });
const throwing = { get context() { throw new Error("from the getter"); } };
const caught = (call: () => void) => {
  try {
    call();
    return "returned";
  } catch (error: any) {
    return `caught ${error.message}`;
  }
};
const log: string[] = [];
const cases: Record<string, (answer: any) => void> = {
  "undefined.test": () => { throw undefined; },
  "null.test": () => { throw null; },
  "zero.test": () => { throw 0; },
  "text.test": () => { throw "text"; },
  "error.test": () => { throw new Error("thrown"); },
  "getter.test": (answer) => { log.push(caught(() => answer(null, throwing))); },
  "late-getter.test": (answer) => {
    setTimeout(() => log.push(caught(() => answer(null, throwing))), 5);
  },
  "twice.test": (answer) => {
    answer(null, other);
    log.push(caught(() => answer(null, other)));
  },
  "twice-late.test": (answer) => {
    setTimeout(() => {
      answer(null, other);
      log.push(caught(() => answer(null, other)));
    }, 5);
  },
  "nested.test": (answer) => {
    const nested = {
      get context() {
        log.push(caught(() => answer(null, other)));
        return other.context;
      },
    };
    setTimeout(() => log.push(caught(() => answer(null, nested))), 5);
  },
};
const options = {
  key, cert: read("localhost-cert"),
  SNICallback: (name: string, answer: any) => cases[name](answer),
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  let ended = () => {};
  server.on("tlsClientError", (error: any) => {
    log.push(`tlsClientError ${error?.code} ${error?.message ?? error}`);
    ended();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const servername of Object.keys(cases)) {
    // A client whose answer threw stays, until it goes away itself.
    const waits = servername.endsWith("getter.test");
    const refused = new Promise<void>((done) => (ended = done));
    const client = tls.connect({
      host: "127.0.0.1", port: server.address().port, servername,
      rejectUnauthorized: false, ALPNProtocols: ["http/1.1"],
    });
    client.on("error", () => {});
    const closed = new Promise<void>((done) => client.on("close", () => done()));
    if (waits) {
      while (log.length === 0) await new Promise((done) => setTimeout(done, 5));
      await new Promise((done) => setTimeout(done, 100));
      log.push(client.destroyed ? "dropped" : "still waits");
      client.destroy();
    }
    await Promise.all([closed, refused]);
    console.log(label, servername, log.splice(0).join(", "));
  }
  server.close();
}
