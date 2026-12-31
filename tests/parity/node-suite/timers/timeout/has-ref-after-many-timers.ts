// A timer that ended keeps the state of its last ref() or unref(), however many
// timers come after it.
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const others = () => {
  for (let i = 0; i < 70_000; i++) clearTimeout(setTimeout(() => {}, 1000));
};

const fired = setTimeout(() => console.log("fired"), 1);
fired.unref();
const cleared = setTimeout(() => {}, 1000);
cleared.unref();
clearTimeout(cleared);
await wait(20);
others();
console.log("unref", fired.hasRef(), cleared.hasRef());
fired.ref();
others();
console.log("ref", fired.hasRef());
fired.unref();
others();
console.log("refresh", fired.refresh().hasRef());
await wait(20);

// process.ref() and process.unref() set the same state.
(process as any).ref(fired);
others();
console.log("process.ref", fired.hasRef());
(process as any).unref(fired);
others();
console.log("process.unref", fired.hasRef());
