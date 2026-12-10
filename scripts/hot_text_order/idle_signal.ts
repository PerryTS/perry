// Signal handling while the loop waits: a handler is registered, the
// process signals itself, the handler runs on a later turn, and exit
// listeners run at the end.
let seen = 0;
process.on("exit", (code) => { console.log(`exit ${code} signals ${seen}`); });
process.on("SIGUSR2", () => {
  seen++;
  if (seen === 2) {
    process.removeAllListeners("SIGUSR2");
    clearTimeout(guard);
  }
});
process.on("SIGTERM", () => { console.log("terminated"); process.exit(1); });
const guard = setTimeout(() => { console.log("no signal"); process.exit(2); }, 5000);
setTimeout(() => process.kill(process.pid, "SIGUSR2"), 10);
setTimeout(() => process.kill(process.pid, "SIGUSR2"), 30);
