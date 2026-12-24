// An instance returned by a factory in another module keeps its native type, so
// `listen` awaited inside an async function binds the port.
import { buildServer } from "./fixtures/server-factory/server.ts";

async function main() {
  const app = buildServer();
  const address = await app.listen({ port: 0, host: "127.0.0.1" });
  const response = await fetch(address + "/health");
  console.log(response.status, await response.text());
  await app.close();
}

main();
