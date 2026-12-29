import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_stream_pause_resume-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/pause.txt";
fs.writeFileSync(p, "abcdef");

await new Promise<void>((resolve) => {
  const chunks: string[] = [];
  let pausedOnce = false;
  const rs = fs.createReadStream(p, { encoding: "utf8", highWaterMark: 2 });
  rs.on("data", (chunk) => {
    chunks.push(chunk);
    if (!pausedOnce) {
      pausedOnce = true;
      rs.pause();
      console.log("read pause immediate:", chunks.join("|"), rs.isPaused());
      setTimeout(() => rs.resume(), 5);
    }
  });
  rs.on("end", () => {
    console.log("read pause chunks:", chunks.join("|"));
    resolve();
  });
});
