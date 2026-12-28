// parity-node-argv: --experimental-stream-iter
// pull() and pullSync() with a start read at that position and leave the
// handle's own position where it was.
import * as fsp from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = await fsp.mkdtemp(join(tmpdir(), "perry-pull-start-"));
const path = join(dir, "digits");
await fsp.writeFile(path, "0123456789");
const next = async (handle: any) => {
  const { bytesRead, buffer } = await handle.read(Buffer.alloc(2), 0, 2, null);
  return buffer.toString("utf8", 0, bytesRead);
};
for (const options of [{ start: 5 }, { start: 5, limit: 3 }, { limit: 3 }]) {
  for (const sync of [false, true]) {
    const handle: any = await fsp.open(path, "r");
    const before = await next(handle);
    let text = "";
    if (sync) for (const batch of handle.pullSync(options)) for (const chunk of batch) text += Buffer.from(chunk);
    else for await (const batch of handle.pull(options)) for (const chunk of batch) text += Buffer.from(chunk);
    console.log(JSON.stringify(options), sync ? "pullSync" : "pull", before, text, JSON.stringify(await next(handle)));
    await handle.close();
  }
}
await fsp.rm(dir, { recursive: true });
