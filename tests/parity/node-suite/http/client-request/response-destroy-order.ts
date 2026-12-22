// `res.destroy(err)` on a response not read to its end emits 'aborted' at once
// and destroys the socket with `err`: the request gets the error first, then
// the response, whose 'close' comes before the request's (#17240). A request
// without an 'error' listener makes the error uncaught.
import * as http from "node:http";

let log: string[] = [];
process.on("uncaughtException", (error) => log.push(`uncaught ${error.message}`));

type Mode = {
  /** The server ends its response. */
  whole?: boolean;
  /** When the client destroys the response. */
  at?: "end" | "data" | "timer";
  agent?: http.Agent | false;
  reason?: Error | null;
  requestListens?: boolean;
  responseListens?: boolean;
  /** Calls through an untyped receiver. */
  untyped?: boolean;
};

async function run(label: string, mode: Mode) {
  log = [];
  const { agent = false, requestListens = true, responseListens = true } = mode;
  const reason = "reason" in mode ? mode.reason : new Error("boom");
  const server = http.createServer((_req, res) => {
    res.write("part");
    if (mode.whole) res.end();
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as any).port;
  await new Promise<void>((resolve) => {
    const req = http.get({ host: "127.0.0.1", port, agent }, (res) => {
      let closed = 0;
      const close = (what: string, target: any) => () => {
        log.push(`${what} close, destroyed ${target.destroyed}`);
        if (++closed === 2) resolve();
      };
      if (responseListens) res.on("error", (e) => log.push(`res error ${e.message}`));
      res.on("aborted", () => log.push("res aborted"));
      res.on("end", () => log.push("res end"));
      res.on("close", close("res", res));
      req.on("close", close("req", req));
      const destroy = () => {
        const target: any = res;
        const returned = mode.untyped ? target.destroy(reason) : res.destroy(reason as Error);
        log.push(`returned ${returned === res}, destroyed ${res.destroyed} ${req.destroyed}`);
        res.destroy(new Error("second"));
      };
      if (mode.at === "end") res.on("end", destroy).resume();
      else if (mode.at === "data") res.once("data", destroy);
      else if (mode.at === "timer") setTimeout(destroy, 20);
      else destroy();
    });
    if (requestListens) req.on("error", (e) => log.push(`req error ${e.message}`));
  });
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  console.log(`${label}\n  ${log.join("\n  ")}`);
}

await run("at the response", {});
await run("untyped receiver", { untyped: true });
await run("at the first data", { at: "data" });
await run("later", { at: "timer" });
await run("without a reason", { reason: undefined });
await run("with null", { reason: null });
await run("the response does not listen", { responseListens: false });
await run("the request does not listen", { requestListens: false });
await run("neither listens", { requestListens: false, responseListens: false });
await run("neither listens, no reason", { reason: undefined, requestListens: false, responseListens: false });
await run("read to its end", { whole: true, at: "end" });
await run("read to its end, neither listens", { whole: true, at: "end", requestListens: false, responseListens: false });
const agent = new http.Agent({ keepAlive: true });
await run("keep-alive agent", { agent });
agent.destroy();

// What listeners do meanwhile changes neither the order nor what still comes,
// and a request that already closed gets no error.
type Pair = { req: http.ClientRequest; res: http.IncomingMessage };
async function meanwhile(label: string, whole: boolean, act: (pair: Pair) => void) {
  log = [];
  const server = http.createServer((_req, res) => {
    res.write("part");
    if (whole) res.end();
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as any).port;
  const req = http.get({ host: "127.0.0.1", port, agent: false }, (res) => {
    act({ req, res });
    res.on("aborted", () => log.push("res aborted"));
    res.on("end", () => log.push("res end"));
    res.on("error", (e) => log.push(`res error ${e.message}`));
    res.on("close", () => log.push("res close"));
  });
  req.on("error", (e) => log.push(`req error ${e.message}`));
  const closed = new Promise<void>((resolve) => req.on("close", () => {
    log.push("req close");
    resolve();
  }));
  await new Promise((resolve) => setTimeout(resolve, 100));
  server.closeAllConnections();
  await closed;
  await new Promise((resolve) => server.close(resolve));
  console.log(`${label}\n  ${log.join("\n  ")}`);
}
const boom = () => new Error("boom");
const fails = () => {
  throw new Error("listener");
};
const afterEof = (res: http.IncomingMessage, reason?: Error) =>
  setTimeout(() => {
    res.destroy(reason);
    log.push("destroyed");
  }, 40);

await meanwhile("received, then destroyed unread", true, ({ res }) => {
  res.pause();
  afterEof(res, boom());
});
await meanwhile("received, then destroyed unread, no reason", true, ({ res }) => {
  res.pause();
  afterEof(res);
});
const soon = (res: http.IncomingMessage) => process.nextTick(() => res.destroy(boom()));
await meanwhile("the request's 'error' listener throws", false, ({ req, res }) => {
  req.prependListener("error", fails);
  soon(res);
});
for (const name of ["error", "close", "aborted"])
  await meanwhile(`the response's '${name}' listener throws`, false, ({ res }) => {
    res.on(name, fails);
    soon(res);
  });
await meanwhile("the request's 'error' listener destroys it", false, ({ req, res }) => {
  req.on("error", () => log.push(`req.destroy, destroyed ${req.destroy().destroyed}`));
  soon(res);
});
for (const name of ["aborted", "error", "close"])
  await meanwhile(`the response's '${name}' listener destroys the request`, false, ({ req, res }) => {
    res.on(name, () => log.push(`req.destroy, destroyed ${req.destroy().destroyed}`));
    soon(res);
  });
await meanwhile("req.destroy() right after", false, ({ req, res }) => {
  process.nextTick(() => {
    res.destroy(boom());
    req.destroy(new Error("other"));
  });
});
