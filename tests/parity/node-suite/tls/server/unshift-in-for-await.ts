import { readFileSync } from "node:fs";
import type { AddressInfo } from "node:net";
import tls from "node:tls";

// What is put back in a TLS client before or inside a `for await` loop, the loop
// receives.
const pem = (name: string) => readFileSync(new URL(`../fixtures/${name}`, import.meta.url));
const options = { key: pem("localhost-key.pem"), cert: pem("localhost-cert.pem") };

for (const back of ["back", Buffer.from("bytes"), null, "before"]) {
  // The peer sends "H", and "T" with its end once it hears "more".
  const server = tls.createServer(options, (socket) => {
    socket.on("error", () => {});
    socket.write("H");
    socket.once("data", () => socket.end("T"));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  const client = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false });
  await new Promise<void>((resolve) => client.once("secureConnect", resolve));
  const timer = setTimeout(() => client.destroy(new Error("the loop stalled")), 2000);
  let all = "";
  if (back === "before") {
    client.unshift(back);
    client.write("more");
  }
  try {
    for await (const chunk of client) {
      if (all === "" && back !== "before") {
        client.unshift(back);
        if (back !== null) client.write("more");
      }
      all += chunk;
    }
    console.log(String(back), "received", all);
  } catch (error: any) {
    console.log(String(back), "received", all, error.message);
  }
  clearTimeout(timer);
  client.destroy();
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
