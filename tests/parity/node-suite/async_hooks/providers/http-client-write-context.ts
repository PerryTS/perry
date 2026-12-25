// The callbacks of what a client request writes run in the context that handed
// the bytes to the socket: the request's own one until it is connected, the
// writer's afterwards. A reused socket keeps nothing of the request before.
import * as http from "node:http";
import * as https from "node:https";
import type { AddressInfo } from "node:net";
import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";
import { CERT, KEY } from "./fixtures/tls-credentials.js";

const storage = new AsyncLocalStorage<string>();
// Sorted: the order of an answer and of a write callback is not the subject.
let lines: string[] = [];
const log = (what: string) => lines.push(`${what} ${storage.getStore()}`);
const flush = () => {
  for (const line of lines.sort()) console.log(line);
  lines = [];
};

const answer: http.RequestListener = (incoming, response) => {
  if (incoming.url === "/hang") return;
  incoming.resume();
  incoming.on("end", () => response.end("ok"));
};

for (const secure of [false, true]) {
  const server = secure
    ? https.createServer({ cert: CERT, key: KEY }, answer)
    : http.createServer(answer);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  const make = (name: string, options: https.RequestOptions = {}) =>
    storage.run(name, () => {
      const request = (secure ? https : http).request({
        host: "127.0.0.1",
        port,
        method: "POST",
        agent: false,
        rejectUnauthorized: false,
        ...options,
      });
      for (const event of ["socket", "finish", "drain", "timeout", "error", "close"]) {
        request.on(event, () => log(`${name}: ${event}`));
      }
      request.on("response", (response) => {
        log(`${name}: response`);
        response.resume();
      });
      return request;
    });
  const closed = (request: http.ClientRequest) =>
    new Promise<void>((resolve) => request.on("close", () => resolve()));

  console.log(secure ? "https" : "http");
  {
    const request = make("early");
    const done = closed(request);
    request.write("a", () => log("early: write outside"));
    storage.run("other", () => request.write("b", () => log("early: write")));
    storage.run("ender", () => request.end("c", () => log("early: end")));
    await done;
    flush();
  }
  {
    const request = make("late");
    const done = closed(request);
    await new Promise<void>((resolve) => request.write("a", () => resolve()));
    await new Promise<void>((resolve) =>
      storage.run("first", () => {
        request.write("b", () => log("late: write"));
        request.write("c", () => {
          log("late: second write");
          resolve();
        });
      }),
    );
    storage.run("ender", () => request.end("d", () => log("late: end")));
    await done;
    flush();
  }
  {
    const request = make("big");
    const done = closed(request);
    await new Promise<void>((resolve) => request.write("a", () => resolve()));
    await new Promise<void>((resolve) =>
      storage.run("writer", () =>
        request.write(Buffer.alloc(4_000_000), () => {
          log("big: write");
          resolve();
        }),
      ),
    );
    storage.run("ender", () => request.end());
    await done;
    flush();
  }
  {
    const request = make("timer", { path: "/hang" });
    const done = closed(request);
    request.end("a", () => {
      log("timer: end");
      request.setTimeout(20, () => request.destroy(new Error("late")));
    });
    await done;
    flush();
  }
  {
    const agent = new (secure ? https : http).Agent({
      keepAlive: true,
      maxSockets: 1,
    });
    const first = make("first", { agent });
    const second = make("second", { agent });
    const done = Promise.all([closed(first), closed(second)]);
    first.end("1", () => log("first: end"));
    second.end("2", () => log("second: end"));
    await done;
    flush();
    agent.destroy();
  }
  {
    const request = make("bound");
    const done = closed(request);
    const callback = storage.run("binder", () =>
      AsyncResource.bind(() => log("bound: end")),
    );
    request.end("x", callback);
    await done;
    flush();
  }
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
log("outside");
flush();
