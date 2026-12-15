// A `'checkContinue'` listener removed while the response is built no longer
// takes the request: `'request'` gets it.
import http from "node:http";

const onCheck = (_req: any, res: any) => { console.log("checkContinue"); res.end(); };
class Response extends http.ServerResponse {
  constructor(req: any, options: any) {
    super(req, options);
    server.removeListener("checkContinue", onCheck);
  }
}
const server: http.Server = http.createServer({ ServerResponse: Response } as any, (_req, res) => {
  console.log("request");
  res.end("ok");
});
server.on("checkContinue", onCheck);
server.listen(0, () => {
  const port = (server.address() as any).port;
  const req = http.request({ port, method: "POST", headers: { Expect: "100-continue" } }, (res) => {
    res.resume();
    res.on("end", () => server.close(() => console.log("closed")));
  });
  req.end("x");
});
