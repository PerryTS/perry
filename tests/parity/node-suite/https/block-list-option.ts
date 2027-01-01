// An https server honours the option; an https client does not read it.
import { readFileSync } from "node:fs";
import https from "node:https";
import net from "node:net";
import { once } from "node:events";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const loopback = new net.BlockList();
loopback.addAddress("127.0.0.1");

for (const blockList of [loopback, new net.BlockList()]) {
  const events: string[] = [];
  const server: any = https.createServer({ key, cert, blockList } as any, (_request, response) => response.end("hello"));
  for (const name of ["connection", "secureConnection", "tlsClientError", "drop"]) {
    server.on(name, () => events.push(name));
  }
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const answer = await new Promise((done) => {
    https
      .get(
        { port: server.address().port, host: "127.0.0.1", rejectUnauthorized: false, agent: false, blockList: loopback } as any,
        (response) => response.resume().on("end", () => done(response.statusCode)),
      )
      .on("error", () => done("refused"));
  });
  console.log(answer, events.join() || "no event", server.blockList === blockList);
  server.close();
}
