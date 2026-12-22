// A forked child ends in three independent steps: its exit, its stdio pipes and
// its IPC channel. 'disconnect' is emitted whichever comes last, and when the
// channel is last it follows 'close'. Each step waits for a file the parent
// writes once it has seen the step before, so the order does not depend on load.
import { fork } from "child_process";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

const WAIT = 'wait_for() { n=0; while [ ! -e "$1" ] && [ $n -lt 1000 ]; do sleep 0.02; n=$((n+1)); done; }\n';
const DROP_IPC = 'eval "exec $NODE_CHANNEL_FD>&-"\n';
let serial = 0;

type Options = { body: string; silent?: boolean; onDisconnect?: () => void };

// `$1` appears when every other close is counted, `$2` at 'disconnect', `$3` at 'exit'.
function run(name: string, { body, silent = true, onDisconnect }: Options): Promise<string> {
  return new Promise((resolve) => {
    const stem = path.join(os.tmpdir(), "gap_fork_order_" + process.pid + "_" + serial++);
    const files = ["sh", "1", "2", "3"].map((ext) => stem + "." + ext);
    const [script, idle, gone, exited] = files;
    fs.writeFileSync(script, WAIT + body);
    // The parity harness runs node with its own execArgv, which fork() would pass to /bin/sh.
    const c: any = fork(script, [idle, gone, exited], {
      execPath: "/bin/sh", execArgv: [], stdio: silent ? ["pipe", "pipe", "pipe", "ipc"] : ["ignore", "ignore", "ignore", "ipc"],
    });
    const ev: string[] = [];
    const note = (event: string) => {
      ev.push(event + "(" + (c.connected ? "connected" : "gone") + (c.channel ? " channel" : "") + ")");
      process.nextTick(() => ev.push("tick:" + event));
      Promise.resolve().then(() => ev.push("job:" + event));
    };
    const poll = setInterval(() => {
      if (c._closesGot !== c._closesNeeded - 1) return;
      clearInterval(poll);
      fs.writeFileSync(idle, "");
    }, 5);
    c.on("disconnect", () => { note("disconnect"); fs.writeFileSync(gone, ""); if (onDisconnect) onDisconnect(); });
    c.on("exit", (code: any) => { note("exit " + code); fs.writeFileSync(exited, ""); });
    c.on("close", (code: any) => {
      clearInterval(poll);
      note("close " + code + " " + (c._closesGot === c._closesNeeded));
      setTimeout(() => {
        for (const f of files) if (fs.existsSync(f)) fs.unlinkSync(f);
        resolve(name + ": " + ev.join(", "));
      }, 20);
    });
  });
}

// 'exec' closes for good; on a function call dash keeps the closed descriptors open to restore them.
const CHANNEL_LAST = '{ exec <&- >&- 2>&-; wait_for "$1"; } &\nexit 3\n';

async function main() {
  console.log(await run("channel last", { body: CHANNEL_LAST }));
  console.log(await run("channel last, no pipes", { body: CHANNEL_LAST, silent: false }));
  console.log(await run("pipes last", { body: DROP_IPC + 'wait_for "$2"\nwait_for "$3" &\nexit 4\n' }));
  console.log(await run("exit last", { body: DROP_IPC + 'exec <&- >&- 2>&-\nwait_for "$1"\nexit 5\n' }));
  console.log(await run("exit last, no pipes", { body: DROP_IPC + 'wait_for "$2"\nexit 6\n', silent: false }));
  const three = await Promise.all([1, 2, 3].map((n) => run("three at once", { body: CHANNEL_LAST.replace("3", String(n)) })));
  console.log(three.join("\n"));
  process.once("uncaughtException", (e) => console.log("uncaught", e.message));
  console.log(await run("throwing listener", { body: CHANNEL_LAST, onDisconnect: () => { throw new Error("from disconnect"); } }));
  // Nothing but this child keeps the process alive for the last one.
  run("before exit", { body: CHANNEL_LAST }).then(console.log);
}
process.on("exit", (code) => console.log("process exit", code));
main();
