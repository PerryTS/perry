import http2 from "node:http2";

function round(session: http2.ClientHttp2Session, text: string): Promise<boolean> {
  return new Promise((resolve, reject) => {
    let got = "";
    let status = 0;
    const request = session.request({ ":path": "/echo", ":method": "POST" });
    request.setEncoding("utf8");
    request.on("response", (headers) => (status = Number(headers[":status"])));
    request.on("data", (chunk: string) => (got += chunk));
    request.on("end", () => resolve(status === 200 && got === text));
    request.on("error", reject);
    request.end(text);
  });
}

/** Listens, then opens `sessions` sessions with ten requests each and counts the right answers. */
export async function serve(sessions: number, name: string) {
  const server = http2.createServer();
  server.on("stream", (stream) => {
    const seen: Buffer[] = [];
    stream.on("data", (chunk: Buffer) => seen.push(chunk));
    stream.on("end", () => {
      stream.respond({ ":status": 200 });
      stream.end(Buffer.concat(seen));
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const { port } = server.address() as { port: number };
  let echoed = 0;
  let pings = 0;
  for (let i = 0; i < sessions; i++) {
    const session = http2.connect(`http://127.0.0.1:${port}`);
    const ponged = new Promise<void>((resolve) => {
      session.on("connect", () =>
        session.ping((error) => {
          if (error === null) pings++;
          resolve();
        }),
      );
    });
    const texts = Array.from({ length: 10 }, (_, j) => `${name} ${i} ${j} ` + "x".repeat(300));
    const answers = await Promise.all(texts.map((text) => round(session, text)));
    echoed += answers.filter(Boolean).length;
    await ponged;
    await new Promise<void>((resolve) => session.close(resolve));
  }
  return { server, result: `${echoed} answers, ${pings} pings` };
}
