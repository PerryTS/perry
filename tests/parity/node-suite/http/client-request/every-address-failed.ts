// A name whose every address refuses the connection fails the request with the
// AggregateError of net: one error for each address.
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";

const lookup = (_host: string, options: any, callback: any) => {
  const all = ["127.0.0.1", "127.0.0.2"].map((address) => ({ address, family: 4 }));
  if (options.all) callback(null, all);
  else callback(null, all[0].address, 4);
};
const named = (port: number, more = {}) => ({ port, host: "x.test", lookup, ...more }) as any;
const text = (error: any, port: number) => error.message.replace(String(port), "PORT");

const probe = net.createServer().listen(0, "127.0.0.1", () => {
  const port = (probe.address() as net.AddressInfo).port;
  probe.close(async () => {
    const requests: [string, () => any][] = [
      ["net", () => net.connect(named(port))],
      ["http", () => http.get(named(port))],
      ["http url", () => http.get(`http://x.test:${port}/`, { lookup } as any)],
      ["http no agent", () => http.get(named(port, { agent: false }))],
      ["http one address", () => http.get(named(port, { autoSelectFamily: false }))],
      ["http ip", () => http.get({ port, host: "127.0.0.1" })],
      ["https", () => https.get(named(port))],
    ];
    for (const [name, open] of requests) {
      const error = await new Promise<any>((resolve) => open().on("error", resolve));
      console.log(name, error.constructor.name, error.code, JSON.stringify(text(error, port)));
      console.log(" ", Object.keys(error).join(), error.address, error.port === port);
      for (const one of error.errors ?? []) {
        console.log(" ", text(one, port), one.code, one.syscall, one.address, one.port === port);
      }
    }
  });
});
