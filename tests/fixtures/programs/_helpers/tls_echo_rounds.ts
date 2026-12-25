import tls from "node:tls";

type Pem = { key: string; cert: string };

function round(port: number, text: string): Promise<boolean> {
  return new Promise((resolve, reject) => {
    let got = "";
    const client = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }, () => {
      client.write(text);
    });
    client.setEncoding("utf8");
    client.on("data", (chunk: string) => {
      got += chunk;
      if (got.length >= text.length) client.end();
    });
    client.on("error", reject);
    client.on("close", () => resolve(got === text));
  });
}

/** Listens, echoes to `connections` clients, ten at a time, and counts the right answers. */
export async function serve(pem: Pem, connections: number, name: string) {
  const server = tls.createServer(pem, (socket) => {
    const seen: string[] = [];
    socket.on("data", (chunk: Buffer) => {
      seen.push(chunk.toString());
      socket.write(chunk);
    });
    socket.on("error", () => seen.push("error"));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const { port } = server.address() as { port: number };
  let echoed = 0;
  for (let i = 0; i < connections; i += 10) {
    const texts = Array.from({ length: 10 }, (_, j) => `${name} ${i + j} ` + "x".repeat(300));
    const answers = await Promise.all(texts.map((text) => round(port, text)));
    echoed += answers.filter(Boolean).length;
  }
  return { server, echoed };
}
