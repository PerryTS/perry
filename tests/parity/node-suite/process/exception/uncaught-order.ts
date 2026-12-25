// When an error thrown by a microtask, a nextTick callback or an 'exit'
// listener is reported, relative to the work queued beside it. Each role runs
// in a child process of its own.
import { spawnSync } from "node:child_process";
import { createServer } from "node:net";

const marker = "__uncaught_order_child__";
const at = process.argv.indexOf(marker);
const role = at < 0 ? "" : process.argv[at + 1];
const log = (...parts: unknown[]) => console.log(...parts);
const fail = (text: string) => () => { throw new Error(text); };
const listen = () => process.on("uncaughtException", (e: any) => {
  log("listener", e.message);
  process.nextTick(() => log("tick of the listener"));
  queueMicrotask(() => log("microtask of the listener"));
});
const exits = (...rest: Array<() => void>) => {
  process.on("exit", (code) => { log("exit", code, process.exitCode); throw new Error("in exit"); });
  for (const next of rest) process.on("exit", next);
};

const roles: Record<string, () => void> = {
  "microtask": () => {
    listen();
    queueMicrotask(() => log("m1"));
    queueMicrotask(fail("m2"));
    queueMicrotask(() => log("m3"));
    Promise.resolve().then(() => log("m4"));
    setTimeout(() => log("timer"), 0);
  },
  "two microtasks": () => { listen(); queueMicrotask(fail("a")); queueMicrotask(fail("b")); },
  "microtask, no listener": () => { queueMicrotask(fail("m1")); queueMicrotask(() => log("never")); },
  "tick": () => {
    listen();
    process.nextTick(() => log("t1"));
    process.nextTick(() => { queueMicrotask(() => log("microtask of t2")); throw new Error("t2"); });
    process.nextTick(() => log("t3"));
    setImmediate(() => log("immediate"));
  },
  "tick before a timer": () => setTimeout(() => {
    listen();
    process.nextTick(fail("t1"));
    process.nextTick(() => log("t2"));
    Promise.resolve().then(() => log("microtask"));
    setImmediate(() => log("immediate"));
  }, 1),
  "tick, nothing else to run": () => { listen(); process.nextTick(fail("t1")); process.nextTick(() => log("t2")); },
  "every tick throws": () => {
    listen();
    for (const name of ["t1", "t2", "t3"]) process.nextTick(fail(name));
    process.nextTick(() => log("t4"));
  },
  "tick in an immediate": () => {
    listen();
    setImmediate(() => { process.nextTick(fail("t1")); process.nextTick(() => log("t2")); });
    setImmediate(() => log("immediate 2"));
  },
  "last tick in an immediate": () => {
    listen();
    setImmediate(() => {
      process.nextTick(fail("t1"));
      process.nextTick(() => log("t2"));
      setImmediate(() => log("next immediate"));
    });
  },
  "tick, no listener": () => { process.nextTick(fail("t1")); process.nextTick(() => log("never")); },
  "tick in beforeExit": () => {
    listen();
    process.once("beforeExit", () => { process.nextTick(fail("t1")); process.nextTick(() => log("t2")); });
  },
  "tick in beforeExit, twice": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    let times = 0;
    process.on("beforeExit", () => {
      log("beforeExit", ++times);
      if (times > 1) return;
      process.nextTick(fail("t1"));
      process.nextTick(() => log("t2"));
      setImmediate(() => log("immediate"));
    });
  },
  "rejection after a microtask": () => {
    listen();
    Promise.reject(new Error("rejected"));
    queueMicrotask(fail("m1"));
    queueMicrotask(() => log("m2"));
  },
  "tick and a rejection, server listening": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    const server = createServer().listen(0, () => {
      const start = Date.now();
      process.on("unhandledRejection", (e: any) => {
        log("rejection", e.message, Date.now() - start < 500);
        server.close();
      });
      Promise.reject(new Error("rejected"));
      process.nextTick(fail("t1"));
    });
  },
  "rejection behind the last tick": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    process.on("unhandledRejection", (e: any) => log("rejection", e.message));
    const rejected = Promise.reject(new Error("rejected"));
    process.on("beforeExit", () => { log("beforeExit"); rejected.catch(() => log("too late")); });
    process.nextTick(fail("t1"));
  },
  "exit listener": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    exits(() => log("never"));
  },
  "exit listener, job queued": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    process.on("exit", () => {
      queueMicrotask(() => { log("never"); process.exitCode = 9; });
      Promise.reject(new Error("rejected"));
    });
    exits();
  },
  "exit listener, listener sets the code": () => {
    process.on("uncaughtException", (e: any) => { log("listener", e.message); process.exitCode = 4; });
    exits();
  },
  "exit listener, listener clears the code": () => {
    process.on("uncaughtException", (e: any) => { log("listener", e.message); process.exitCode = undefined; });
    process.exitCode = 5;
    exits();
  },
  "exit listener, listener exits": () => {
    process.on("uncaughtException", (e: any) => { log("listener", e.message); process.exit(3); });
    exits();
  },
  "exit listener, exit code": () => {
    process.on("uncaughtException", (e: any) => log("listener", e.message));
    process.exitCode = 5;
    exits();
  },
  "exit listener, no listener": () => exits(() => log("never")),
  "exit listener, exit code, no listener": () => { process.exitCode = 5; exits(); },
  "exit listener and listener throw": () => {
    process.on("uncaughtException", (e: any) => { log("listener", e.message); throw e; });
    exits();
  },
  "exit listener after an uncaught error": () => { exits(); setTimeout(fail("first"), 1); },
  "exit listener sets the code": () => {
    process.on("exit", () => { process.exitCode = 9; throw new Error("in exit"); });
    setTimeout(fail("first"), 1);
  },
  "exit listener clears the code": () => {
    process.on("exit", () => { process.exitCode = undefined; });
    setTimeout(fail("first"), 1);
  },
  "process.exit throws": () => {
    exits();
    try { process.exit(3); } catch (e: any) { log("caught", e.message); }
    log("goes on", process.exitCode);
  },
  "process.exit twice": () => {
    exits();
    try { process.exit(3); } catch (e: any) { log("caught", e.message); }
    process.exit(4);
  },
};

if (role) {
  roles[role]();
} else {
  const script = process.argv[1];
  const self = typeof script === "string" && script.endsWith(".ts") ? [script] : [];
  for (const name of Object.keys(roles)) {
    const child = spawnSync(process.execPath, [...self, marker, name], { encoding: "utf8" });
    const reported = child.stderr.match(/^Error: .*/m)?.[0];
    console.log(`${name}: status=${child.status} reported=${reported}\n${child.stdout}`);
  }
}
