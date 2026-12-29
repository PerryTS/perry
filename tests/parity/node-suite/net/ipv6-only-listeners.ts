// A server that asks for `ipv6Only` takes no IPv4 client, whatever its kind.
import http from "node:http";
import http2 from "node:http2";
import net from "node:net";
import tls from "node:tls";

function connects(host: string, port: number): Promise<string> {
  return new Promise((resolve) => {
    const socket = net.connect(port, host, () => {
      socket.destroy();
      resolve("connected");
    });
    socket.on("error", (error: any) => resolve(error.code));
  });
}

const servers: [string, () => any][] = [
  ["net", () => net.createServer((socket) => socket.on("error", () => {}))],
  ["tls", () => tls.createServer({}, () => {})],
  ["http", () => http.createServer()],
  ["http2", () => http2.createServer()],
];
for (const [name, create] of servers) {
  for (const options of [{ ipv6Only: true }, { ipv6Only: false }, {}]) {
    const server = create();
    server.on("tlsClientError", () => {});
    await new Promise<void>((resolve) => server.listen({ port: 0, host: "::", ...options }, resolve));
    const { port, family } = server.address();
    const answers = [await connects("::1", port), await connects("127.0.0.1", port)];
    console.log(name, JSON.stringify(options), family, answers.join(" "));
    await new Promise((resolve) => server.close(resolve));
  }
}
