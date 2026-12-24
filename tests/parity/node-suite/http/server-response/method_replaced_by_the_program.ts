import http, { IncomingMessage, ServerResponse } from "node:http";

class Logged extends ServerResponse {
  end(...args: any[]): any {
    console.log("subclass end");
    return (super.end as any)(...args);
  }
}

const servers = [
  http.createServer((_req: IncomingMessage, res: ServerResponse) => {
    const end = res.end;
    (res as any).end = function (...args: any[]) {
      console.log("own end", args[0]);
      return (end as any).apply(this, args);
    };
    res.end("one");
  }),
  http.createServer({ ServerResponse: Logged as any }, (_req: IncomingMessage, res: ServerResponse) => {
    res.end("two");
  }),
  http.createServer((req: IncomingMessage, res: ServerResponse) => {
    (res as any).locals = 1;
    res.setHeader("x-url", req.url!);
    console.log(res.getHeader("x-url"), res.hasHeader("x-none"));
    res.end("three");
  }),
];

for (const server of servers) {
  await new Promise<void>((done) => {
    server.listen(0, () => {
      http.get({ port: (server.address() as any).port, path: "/p" }, (reply) => {
        reply.on("data", (chunk) => console.log(String(chunk)));
        reply.on("end", () => server.close(() => done()));
      });
    });
  });
}
