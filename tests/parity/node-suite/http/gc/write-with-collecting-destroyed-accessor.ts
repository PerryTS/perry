// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=1 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1
// `write()` reads `destroyed`, here an accessor whose allocations move the
// chunk, the callback and the response.
import http from "node:http";

let kept: object[] = [];
const log: string[] = [];
class Response extends (http.ServerResponse as any) {
  asked = false;
  gone = false;
  get destroyed() {
    if (!(this as any).asked) return false;
    kept = [];
    for (let i = 0; i < 50; i++) kept.push({ i, text: `v${i}` });
    return (this as any).gone;
  }
  set destroyed(_value: boolean) {}
}
const server = http.createServer({ ServerResponse: Response } as any, (request, response: any) => {
  const [, state, form] = request.url!.split("/");
  const chunk = `chunk of ${request.url}`;
  const callback = (error: any) => log.push(`${request.url} callback ${error?.code}`);
  const write = "write";
  response.asked = true;
  response.gone = state === "gone";
  if (form === "short") response.write(chunk, callback);
  else if (form === "full") response.write(chunk, "utf8", callback);
  else response[write](chunk, callback);
  response.asked = false;
  if (state === "gone") setTimeout(() => request.socket.destroy(), 30);
  else response.end();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const state of ["gone", "open"]) {
  for (const form of ["short", "full", "computed"]) {
    const answer = await new Promise<string>((done) => {
      const options = { port, host: "127.0.0.1", agent: false as const, path: `/${state}/${form}` };
      http
        .get(options, (response) => {
          let text = "";
          response.on("data", (data) => (text += data));
          response.on("end", () => done(text));
        })
        .on("error", (error: any) => done(error.code));
    });
    console.log(answer, log.splice(0).join(", "));
  }
}
server.close();
