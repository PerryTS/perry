// A signal listener is called with the signal's name and number, however it is
// registered. Every listener gets both, also after an earlier one allocated.
// A removed listener is not called.
const settle = () => new Promise((resolve) => setTimeout(resolve, 30));
const show = (label: string) => function (...args: unknown[]) {
  console.log(label, args.length, args.map((arg) => `${typeof arg} ${arg}`).join(", "));
};

async function main() {
  for (const signal of ["SIGTERM", "SIGINT", "SIGHUP", "SIGUSR2"] as const) {
    const stays = show(`${signal} on`);
    const removed = show(`${signal} removed`);
    process.on(signal, stays);
    process.on(signal, () => {
      const kept: string[][] = [];
      for (let i = 0; i < 20000; i++) kept[i % 100] = [`${signal}-${i}`];
      console.log(signal, "allocates", kept.length);
    });
    process.on(signal, removed);
    process.addListener(signal, show(`${signal} addListener`));
    process.once(signal, show(`${signal} once`));
    process.prependListener(signal, show(`${signal} first`));
    process.off(signal, removed);
    console.log(signal, process.listenerCount(signal));
    process.kill(process.pid, signal);
    await settle();
    process.kill(process.pid, signal);
    await settle();
    process.removeListener(signal, stays);
    process.kill(process.pid, signal);
    await settle();
    process.removeAllListeners(signal);
    console.log(signal, process.listenerCount(signal));
  }
  // The shape of a server's shutdown handler: the name picks the exit code.
  const shutdown = (signal: NodeJS.Signals) => {
    process.exit(signal === "SIGTERM" ? 143 : signal === "SIGINT" ? 130 : 128);
  };
  process.on("exit", (code) => console.log("exit", code));
  process.on("SIGTERM", shutdown);
  process.kill(process.pid, "SIGTERM");
  await settle();
  console.log("not reached");
}
main();
