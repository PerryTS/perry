// The UI integration test runs this same schedule with App taking over the loop.
export function runTimers(start: () => void) {
  let ticks = 0;
  let second = false;
  function finish() {
    // Window startup may take longer than all the deadlines.
    if (second && ticks >= 2) {
      console.log("interval", ticks);
      process.exit(0);
    }
  }

  setTimeout(() => {
    console.log("first timer");
    const pending = setTimeout(() => {
      console.log("cancelled timer fired");
      process.exit(1);
    }, 50);
    setTimeout(() => clearTimeout(pending), 5);
    setTimeout(() => {
      console.log("second timer");
      second = true;
      finish();
    }, 100);
    start();
  }, 0);

  setTimeout(() => console.log("pre-existing timer"), 1);
  const interval = setInterval(() => {
    ticks++;
    if (ticks === 2) clearInterval(interval);
    finish();
  }, 10);
}
