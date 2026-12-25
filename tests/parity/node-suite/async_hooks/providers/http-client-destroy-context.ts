// The callbacks of a request that is destroyed with a write pending keep the
// context of their own request, also on a socket that the agent reuses.
import * as http from "node:http";
import { AsyncLocalStorage } from "node:async_hooks";

const storage = new AsyncLocalStorage<string>();
const server = http.createServer((request, response) => {
  request.on("error", () => {});
  if (request.url === "/pending") return;
  request.resume();
  request.on("end", () => response.end("ok"));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address() as any;
const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });

const send = (name: string, body: Buffer) => {
  const seen = (what: string) => console.log(name, what, storage.getStore());
  let request!: http.ClientRequest;
  const closed = new Promise<void>((resolve) =>
    storage.run(name, () => {
      request = http.request({ port, host: "127.0.0.1", agent, method: "POST", path: `/${name}` }, (response) => {
        seen("response");
        response.resume();
      });
      request.on("error", (error: any) => seen(`error ${error.code}`));
      request.on("close", () => {
        seen(`close ${request.reusedSocket}`);
        resolve();
      });
      request.write(body, (error) => seen(`write ${Boolean(error)}`));
      request.end("z", ((error: any) => seen(`end ${Boolean(error)}`)) as any);
    }),
  );
  return { request, closed };
};

await send("done", Buffer.from("a")).closed;
await new Promise((resolve) => setTimeout(resolve, 20));
const pending = send("pending", Buffer.alloc(8_000_000));
setTimeout(() => storage.run("other", () => pending.request.destroy()), 100);
await pending.closed;
process.exit(0);
