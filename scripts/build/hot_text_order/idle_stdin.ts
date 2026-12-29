// An interactive program's wait: it reads standard input as it arrives,
// keeps a signal handler and a timer, and finishes when the input ends.
let lines = 0;
let bytes = 0;
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk: string) => {
  bytes += chunk.length;
  lines += chunk.split("\n").length - 1;
});
process.stdin.on("end", () => {
  clearInterval(heartbeat);
  process.off("SIGINT", onInterrupt);
  console.log(`stdin ${lines} lines ${bytes} bytes`);
});
function onInterrupt(): void { console.log("interrupted"); process.exit(130); }
process.on("SIGINT", onInterrupt);
const heartbeat = setInterval(() => {}, 50);
process.stdout.on("resize", () => {});
