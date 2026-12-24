import { createServer } from "node:http";

// The server never answers /hold, so each abort arrives before the head. The
// allocations around fetch() can move the signal while the request starts.
const server = createServer((req, res) => {
  if (req.url === "/hold") return;
  res.end("ok");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const origin = "http://127.0.0.1:" + (server.address() as any).port;

let kept: unknown[] = [];
function churn(seed: number) {
  const round: unknown[] = [];
  for (let i = 0; i < 400; i++) round.push({ i, text: "churn" + (seed + i), list: [i, seed] });
  kept.push(round);
  if (kept.length > 16) kept = [];
}

const wrong: string[] = [];
let rejected = 0;
for (let round = 0; round < 40; round++) {
  const jobs: { controller: AbortController; reason: any; result: Promise<Response> }[] = [];
  for (let i = 0; i < 8; i++) {
    churn(round * 8 + i);
    const controller = new AbortController();
    const reason = { id: round * 8 + i, text: "reason " + i };
    const result = fetch(origin + "/hold", { signal: controller.signal });
    churn(round + i);
    jobs.push({ controller, reason, result });
  }
  // Half before the connection is up, half with the request in flight.
  if (round % 2 === 1) await new Promise((resolve) => setTimeout(resolve, 5));
  for (const { controller, reason } of jobs) {
    controller.abort(reason);
    churn(round);
  }
  for (const [i, { reason, result }] of jobs.entries()) {
    try {
      const response = await result;
      wrong.push(round + " " + i + " status " + response.status);
    } catch (error: any) {
      rejected++;
      if (error !== reason || error.id !== round * 8 + i || error.text !== "reason " + i) {
        wrong.push(round + " " + i + " " + error);
      }
    }
  }
}
console.log("aborted", rejected, "wrong", wrong.length, wrong.slice(0, 5).join("; "));
console.log("after", await (await fetch(origin + "/")).text());
server.closeAllConnections();
server.close();
