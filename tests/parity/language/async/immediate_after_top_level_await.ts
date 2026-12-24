// The module body settles from a timer callback. The immediate that callback
// queued runs in the check phase of the same loop turn, ahead of a timeout
// queued beside it, which waits for the next turn's timers phase.
await new Promise<void>((resolve) =>
  setTimeout(() => {
    setImmediate(() => console.log("immediate"));
    setTimeout(() => console.log("timeout"), 0);
    resolve();
  }, 1),
);
// The timeout is due before the loop goes on.
const end = Date.now() + 20;
while (Date.now() < end);
console.log("body");
