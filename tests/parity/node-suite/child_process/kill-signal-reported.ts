// The signal that a killed child reports; Windows has four, and any other one ends it as SIGKILL.
import { spawn } from "node:child_process";

if (process.env.PERRY_TEST_CHILD) {
  setTimeout(() => {}, 20000);
} else {
  for (const signal of ["SIGHUP", "SIGINT", "SIGTERM", "SIGKILL", "SIGQUIT", "SIGUSR2", 1, 15] as any[]) {
    const child = spawn(process.execPath, process.argv.slice(1), {
      env: { ...process.env, PERRY_TEST_CHILD: "1" },
      stdio: "ignore",
    });
    await new Promise<void>((done) => {
      child.on("exit", (code, by) => { console.log(signal, code, by, child.signalCode, child.killed); done(); });
      child.on("spawn", () => {
        try { console.log(child.kill(signal)); }
        catch (error: any) { console.log(signal, error.code); child.kill("SIGKILL"); }
      });
    });
  }
}
