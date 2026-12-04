import * as http from "node:http";
const limit = { name: "limit" };
const reject = { name: "reject" };
class Response extends http.ServerResponse {
    constructor(req: any, options: any) {
        super(req, options);
        console.log("reject option", options.rejectNonStandardBodyWrites === reject);
    }
}
const server: any = http.createServer({ ServerResponse: Response }, (req: any, res: any) => {
    console.log("response limit", res._maxRequestsPerSocket === limit);
    res.end("ok");
});
server.maxRequestsPerSocket = limit;
server.rejectNonStandardBodyWrites = reject;
server.listen(0, "127.0.0.1", () => {
    http.get({ host: "127.0.0.1", port: server.address().port }, (res: any) => {
        res.on("data", () => {});
        res.on("end", () => server.close());
    });
});
