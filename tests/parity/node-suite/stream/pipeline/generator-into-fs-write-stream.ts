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
} finally {
  rmSync(dir, { recursive: true, force: true });
}
