// worker.kill() of the primary: a falsy signal is SIGTERM, 0 too.
import cluster from "node:cluster";

if (cluster.isWorker) {
  setInterval(() => {}, 1_000);
} else {
  for (const signal of [0, null, "", false, undefined, "SIGKILL", 9, "sigint", "SIGFOO"] as any[]) {
    const worker = cluster.fork();
    const watchdog = setTimeout(() => worker.process.kill("SIGHUP"), 5_000);
    const end = new Promise((resolve) => worker.once("exit", (code, by) => resolve(`${code} ${by}`)));
    await new Promise<void>((resolve) => worker.once("online", () => resolve()));
    let result: unknown;
    try {
      result = worker.kill(signal);
    } catch (error: any) {
      result = `${error.name} ${error.code} ${error.message}`;
      worker.process.kill("SIGHUP");
    }
    console.log(typeof signal, signal, result, await end);
    clearTimeout(watchdog);
  }
}
