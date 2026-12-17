// cluster.fork(env) copies the env (each value a Get) and the settings into a
// fresh option bag, validates them and decorates the worker: getters and
// allocations that can collect and move the env, the settings, the option bag
// and the worker. The worker must see every env value, and the primary's
// worker must keep its listeners and its registry entry.
import cluster from "node:cluster";

let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 100000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}

if (cluster.isPrimary) {
  cluster.setupPrimary({
    get silent(): boolean {
      churn();
      return false;
    },
  } as any);
  const env: any = {};
  for (const k of ["CPROOT_A", "CPROOT_B", "CPROOT_C"]) {
    Object.defineProperty(env, k, {
      enumerable: true,
      get() {
        churn();
        return k.toLowerCase() + "!";
      },
    });
  }
  const worker = cluster.fork(env);
  churn();
  const watchdog = setTimeout(() => worker.kill(), 10_000);
  watchdog.unref();
  worker.once("message", (message: any) => {
    churn();
    console.log(JSON.stringify(message), worker.id, cluster.workers![worker.id] === worker);
    worker.disconnect();
  });
  worker.once("exit", (code: any) => {
    clearTimeout(watchdog);
    console.log("exit", code);
  });
} else {
  cluster.worker!.send({
    a: process.env.CPROOT_A,
    b: process.env.CPROOT_B,
    c: process.env.CPROOT_C,
    id: cluster.worker!.id,
  });
}
