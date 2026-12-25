import http, { IncomingMessage, ServerResponse } from "node:http";

class Logged extends ServerResponse {
  end(...args: any[]): any {
    console.log("subclass end");
    return (super.end as any)(...args);
  }
}

const app = Object.create(http.ServerResponse.prototype, {
  send: {
    value(body: any) {
      return this.end(body);
    },
  },
  setHeader: {
    value(name: string, value: any) {
      console.log("prototype setHeader", name);
      return http.ServerResponse.prototype.setHeader.call(this, name, value);
    },
  },
});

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
    res.setHeader("x-sub", "s");
    console.log(res.getHeader("x-sub"));
    res.end("two");
  }),
  http.createServer((req: IncomingMessage, res: ServerResponse) => {
    (res as any).locals = 1;
    (res as any).req = req;
    (req as any).user = { name: "u" };
    res.setHeader("x-url", req.url!);
    console.log(res.getHeader("x-url"), res.hasHeader("x-none"), req.method);
    res.end("three");
  }),
  http.createServer((req: IncomingMessage, res: ServerResponse) => {
    (res as any).locals = 1;
    Object.setPrototypeOf(res, app);
    Object.defineProperty(res, "getHeader", { value: () => "defined" });
    res.setHeader("x-app", "a");
    console.log(res.getHeader("x-app"), res.hasHeader("x-app"));
    const pause = req.pause;
    (req as any).pause = function () {
      console.log("own pause");
      return pause.call(this);
    };
    req.pause();
    req.resume();
    (res as any).send("four");
  }),
  http.createServer((_req: IncomingMessage, res: ServerResponse) => {
    const replaced = (name: string) => () => console.log("too late", name);
    res.setHeader("x-late", (((res as any).setHeader = replaced("setHeader")), "native"));
    console.log(res.getHeader("x-late"));
    const end = res.end;
    (res as any).end = function (this: any, text: string) {
      console.log("own end", text, this === res);
      return end.call(this, text);
    };
    res.end((((res as any).end = replaced("end")), "five"));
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
