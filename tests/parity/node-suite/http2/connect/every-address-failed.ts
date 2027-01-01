// A session to a name whose every address refuses the connection fails as a
// socket of net does, and so does a request that waits for it. Options
// that ask for one address give the error of that one.
import * as http2 from "node:http2";
import * as net from "node:net";

const fail = (emitter: any) => new Promise<any>((resolve) => emitter.on("error", resolve));
const probe = net.createServer().listen(0, "127.0.0.1", () => {
  const port = (probe.address() as net.AddressInfo).port;
  probe.close(async () => {
    const show = (error: any) => [
      error.constructor.name,
      error.code,
      error.message.replace(String(port), "PORT"),
      (error.errors ?? []).map((one: any) => one.message.replace(String(port), "PORT")),
    ];
    const plain = show(await fail(net.connect(port, "localhost")));
    for (const scheme of ["http", "https"]) {
      const session = http2.connect(`${scheme}://localhost:${port}`);
      const request = fail(session.request({ ":path": "/" }));
      const error = await fail(session);
      console.log(scheme, JSON.stringify(show(error)) === JSON.stringify(plain), error.code);
      console.log(scheme, "request", (await request).code);
      for (const one of [{ autoSelectFamily: false }, { family: 4 }] as any[]) {
        const error = await fail(http2.connect(`${scheme}://localhost:${port}`, one));
        const single = await fail(net.connect({ port, host: "localhost", ...one }));
        console.log(scheme, JSON.stringify(show(error)) === JSON.stringify(show(single)));
      }
    }
  });
});
