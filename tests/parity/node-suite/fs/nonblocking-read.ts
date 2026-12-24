// `openSync` passes O_NONBLOCK through to open(2), and a failing `readSync`
// surfaces the syscall error instead of reporting EOF.
import { openSync, readSync, closeSync, constants } from "fs";

import { mkdtempSync, rmSync } from "fs";
import { execFileSync } from "child_process";
import { tmpdir } from "os";
import { join } from "path";

const dir = mkdtempSync(join(tmpdir(), "perry-nonblock-"));

// The fifo and the descriptor must be released even when an assertion below
// throws, or a failing run leaves a temp directory (and an open fd) behind on
// every retry.
try {
  const fifo = join(dir, "fifo");
  execFileSync("mkfifo", [fifo]);

  // O_RDWR keeps a writer open: without one, the read is a clean EOF.
  const fd = openSync(fifo, constants.O_RDWR | constants.O_NONBLOCK);
  try {
    const buf = Buffer.alloc(16);
    let code: unknown = null;
    try {
      readSync(fd, buf, 0, 16, null);
      throw new Error("readSync resolved instead of raising EAGAIN");
    } catch (err) {
      code = err.code;
    }

    if (code !== "EAGAIN") {
      throw new Error(`readSync on an empty non-blocking FIFO reported ${code}, expected EAGAIN`);
    }
  } finally {
    closeSync(fd);
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}

console.log("nonblocking-read ok");
