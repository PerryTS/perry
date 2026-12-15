// pipeline() from a generator function source into an fs.WriteStream writes
// every chunk and resolves after the file is finished (#16669).
import { pipeline } from "node:stream/promises";
import { pipeline as pipelineCb } from "node:stream";
import { createWriteStream, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "perry-pipeline-fs-"));
try {
  const a = join(dir, "a.txt");
  await pipeline(async function* () {
    yield "a";
    yield "b";
  }, createWriteStream(a));
  console.log("promise:", JSON.stringify(readFileSync(a, "utf8")));

  const b = join(dir, "b.txt");
  await new Promise<void>((resolve) => {
    pipelineCb(
      function* () {
        yield "x";
        yield Buffer.from("y");
      },
      createWriteStream(b),
      (err) => {
        console.log("callback err:", err ?? null);
        console.log("callback:", JSON.stringify(readFileSync(b, "utf8")));
        resolve();
      },
    );
  });

  // A destination already destroyed or ended fails instead of hanging.
  const destroyed = createWriteStream(join(dir, "c.txt"));
  destroyed.destroy();
  await pipeline(async function* () {
    yield "a";
  }, destroyed).then(
    () => console.log("destroyed: resolved"),
    (e) => console.log("destroyed:", e.code),
  );
  const ended = createWriteStream(join(dir, "d.txt"));
  ended.end();
  await pipeline(async function* () {
    yield "a";
  }, ended).then(
    () => console.log("ended: resolved"),
    (e) => console.log("ended:", e.code),
  );
} finally {
  rmSync(dir, { recursive: true, force: true });
}
