import { Resolver } from "node:dns";
import { Resolver as PromiseResolver } from "node:dns/promises";
import { startDnsServer } from "../fixtures/local-dns-server.mjs";

const server = await startDnsServer();
try {
  const servers = [`127.0.0.1:${server.port}`];
  const callback = new Resolver();
  callback.setServers(servers);
  const values = await new Promise<string[]>((resolve, reject) => {
    Resolver.prototype.resolve4.call(callback, "example.test", (err, records) => {
      if (err) reject(err);
      else resolve(records);
    });
  });
  console.log(values.join(","));
  const promises = new PromiseResolver();
  promises.setServers(servers);
  const records = await PromiseResolver.prototype.resolve4.call(promises, "example.test");
  console.log(records.join(","));
} finally {
  await server.close();
}

for (const receiver of [null, undefined, {}]) {
  try {
    Resolver.prototype.resolve4.call(receiver, "example.test", () => {});
  } catch (e: any) {
    console.log(e.name, e.message);
  }
  try {
    const query = PromiseResolver.prototype.resolve6.call(receiver, "example.test");
    console.log(query instanceof Promise);
    await query;
  } catch (e: any) {
    console.log(e.name, e.message);
  }
}
