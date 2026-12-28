import fs from "node:fs";
import fsp from "node:fs/promises";
import os from "node:os";
import path from "node:path";

// A handle that cannot be read ends its lines with the read error, not with a
// file that looks empty.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lines-"));
const file = path.join(dir, "f");
for (const flags of ["w", "a", "r", "r+"]) {
  fs.writeFileSync(file, "a\nb\n");
  const handle = await fsp.open(file, flags);
  const lines: string[] = [];
  try {
    for await (const line of handle.readLines()) lines.push(line);
    console.log(flags, lines.join());
  } catch (e: any) {
    console.log(flags, lines.join(), e.code, e.syscall);
  }
  await handle.close().catch(() => {});
}
fs.rmSync(dir, { recursive: true });
