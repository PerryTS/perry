// Slots 3 and up of `stdio` reach the child whatever they are: a pipe carries
// bytes both ways, a number and `inherit` give the parent's descriptor, and a
// descriptor that is not open makes the call throw.
import { fork, spawn, spawnSync } from "node:child_process";
import { closeSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, writeFileSync, writeSync } from "node:fs";
import { Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROLE = "EXTRA_DESCRIPTORS_ROLE";
const env = (role: string) => ({ ...process.env, [ROLE]: role });
const closed = (child: any) => new Promise((resolve) => child.on("close", resolve));
const text = (stream: any) => {
  const read = { all: "" };
  stream.on("data", (chunk: any) => (read.all += chunk));
  return read;
};

if (process.env[ROLE] === "inherit") {
  // Descriptor 3 came from the parent and goes on to this one's child.
  const child = spawn("node", ["-e", "process.stdout.write(require('fs').readFileSync(3))"], {
    stdio: ["ignore", "inherit", "inherit", "inherit"],
  });
  child.on("close", (code) => process.exit(code ?? 1));
} else if (process.env[ROLE] === "gap") {
  process.exit();
} else if (process.env[ROLE] === "fork") {
  writeSync(4, "from the fork");
  process.send!("ready", () => process.disconnect());
} else {
  const dir = mkdtempSync(join(tmpdir(), "perry-extra-descriptors-"));
  const file = (name: string) => {
    writeFileSync(join(dir, name), `${name}\n`);
    return openSync(join(dir, name), "r");
  };

  {
    const echo =
      "const fs=require('fs');const b=Buffer.alloc(9);const n=fs.readSync(3,b);" +
      "fs.writeSync(3,b.toString('utf8',0,n).toUpperCase());fs.writeSync(5,'five');" +
      "process.stdout.write(fs.readFileSync(6))";
    const six = file("six");
    const child = spawn("node", ["-e", echo], { stdio: ["ignore", "pipe", "inherit", "pipe", "ignore", "pipe", six] });
    closeSync(six);
    const [three, four, five]: any[] = child.stdio.slice(3);
    console.log("slots", three instanceof Socket, four, five instanceof Socket, child.stdio[6], child.stdio.length);
    const [out, back, only] = [child.stdout, three, five].map(text);
    console.log("write", three.write("ping"));
    console.log("pipe", await closed(child), JSON.stringify([out.all, back.all, only.all]));
  }

  {
    const three = file("three");
    const child = spawn(process.execPath, [process.argv[1]], {
      env: env("inherit"),
      stdio: ["ignore", "pipe", "inherit", three],
    });
    closeSync(three);
    const out = text(child.stdout);
    console.log("inherit", await closed(child), JSON.stringify(out.all));
  }

  {
    const child = fork(process.argv[1], { env: env("fork"), stdio: ["ignore", "inherit", "inherit", "ipc", "pipe"] });
    const four = text(child.stdio[4]);
    const message = new Promise((resolve) => child.on("message", resolve));
    console.log("fork", await message, await closed(child), four.all);
  }

  {
    // An empty element is no slot, also before the channel.
    const child = fork(process.argv[1], { env: env("gap"), stdio: ["ignore", "ignore", "ignore", , "pipe", "ipc"] as any });
    console.log("gap", child.stdio.map((stream) => stream !== null).join());
    await closed(child);
  }

  {
    // An end from the parent is an end for the child.
    const count = "let n=0;const s=require('fs').createReadStream(null,{fd:3});s.on('data',c=>n+=c.length);s.on('end',()=>console.log(n))";
    const child = spawn("node", ["-e", count], { stdio: ["ignore", "pipe", "inherit", "pipe"] });
    const out = text(child.stdout);
    (child.stdio[3] as any).end(Buffer.alloc(300_000));
    console.log("end", await closed(child), out.all.trim());
  }

  // Node on a Mac also refuses `inherit` of a closed slot, which Perry leaves closed on unix.
  for (const slot of process.platform === "win32" ? [987_654, "inherit"] : [987_654]) {
    const stdio: any[] = Array(200).fill("ignore");
    stdio.push(slot);
    try {
      spawn("node", ["-e", "0"], { stdio });
      console.log("not refused");
    } catch (error: any) {
      console.log("closed descriptor", error.message, error.code, error.syscall, Object.keys(error).join());
    }
  }
  const open = () => (process.platform === "win32" ? 0 : readdirSync("/dev/fd").length);
  const before = open();
  for (const slot of [0, 1, 2, 4]) {
    const stdio: any[] = ["ignore", "pipe", "pipe", "ipc", "pipe"];
    stdio[slot] = 987_654;
    for (let i = 0; i < 10; i++) {
      for (const start of [() => fork("x", { stdio }), () => spawn("node", ["-e", "0"], { stdio: stdio.with(3, "pipe") })]) {
        try {
          start();
          console.log("not refused");
        } catch (error: any) {
          if (i === 0) console.log("closed descriptor in slot", slot, error.message);
        }
      }
    }
    const run = spawnSync("node", ["-e", "0"], { stdio: stdio.with(3, "pipe") });
    console.log("sync", run.status, run.error?.message);
  }
  console.log("the pipes are closed:", open() - before < 10);
  for (const start of [() => spawn("/no/such/program", [], { stdio: Array(5).fill("pipe") }), () => fork("x", { execPath: "/no/such/program", stdio: ["pipe", "pipe", "pipe", "ipc", "pipe"] })]) {
    const error: any = await new Promise((resolve) => start().on("error", resolve));
    console.log("missing program", error.code);
  }
  rmSync(dir, { recursive: true, force: true });
}
