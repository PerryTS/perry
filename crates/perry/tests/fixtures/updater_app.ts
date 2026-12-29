// The program that `updater_module.rs` installs and updates. `9.9.9` in the
// line below is replaced by the version of each build.
import { checkForUpdate, initUpdater, markHealthy, type Update } from "perry/updater";
import { appendFileSync, existsSync } from "node:fs";

// No start may outlive the test.
setTimeout(() => process.exit(9), 60_000).unref();

const VERSION = "9.9.9";
const { STARTED, MANIFEST, KEY, SKIP_DOWNLOAD, CRASH, HOLD } = process.env;

async function main(): Promise<void> {
  appendFileSync(STARTED!, VERSION + "\n");
  await initUpdater();
  if (CRASH === "abort " + VERSION) process.abort();
  if (CRASH === "throw " + VERSION) {
    setTimeout(() => { throw new Error("broken version"); }, 1);
    return;
  }
  while (HOLD && !existsSync(HOLD)) await new Promise((go) => setTimeout(go, 50));
  if (!MANIFEST) {
    markHealthy();
    return;
  }
  const update: Update | null = await checkForUpdate({
    manifestUrl: MANIFEST,
    publicKey: KEY!,
    currentVersion: VERSION,
  });
  if (update === null) {
    console.log("nothing newer");
    return;
  }
  console.log("offered", update.version);
  try {
    if (!SKIP_DOWNLOAD) {
      await update.download((done, total) => console.log("downloaded", done === total));
    }
  } catch (error) {
    console.log("download:", (error as Error).message);
    console.log("staged:", existsSync(update.stagedPath) || existsSync(`${update.stagedPath}.${process.pid}.tmp`));
  }
  // Also after a failed download: a program may ignore the error.
  await update.installAndRelaunch();
}

main().catch((error) => {
  console.log("error:", error.message);
  process.exitCode = 3;
});
