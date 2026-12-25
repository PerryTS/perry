// A `break` or `continue` in a finally replaces the completion that entered it,
// also one that return() or throw() brought to a suspended generator.
const log: string[] = [];
function* breaks(): any { for (;;) { try { yield 1; return "x"; } finally { log.push("f"); break; } } yield "after"; }
function* continues(): any { for (let i = 0; i < 3; i++) { try { yield i; } finally { log.push("f" + i); if (i < 2) continue; } } yield "after"; }
function* labeled(): any { out: for (;;) { for (;;) { try { yield 1; } finally { log.push("f"); break out; } } } yield "after"; }
function* innerSuspended(): any { for (;;) { try { try { return 1; } finally { yield 2; } } finally { log.push("f"); break; } } yield "after"; }
function* inSwitch(): any { for (let i = 0; i < 2; i++) { try { yield i; } finally { switch (i) { case 0: log.push("case"); continue; default: break; } log.push("end"); } } yield "after"; }
function* twice(): any { for (;;) { try { for (;;) { try { yield 1; } finally { log.push("in"); break; } } log.push("between"); } finally { log.push("out"); break; } } yield "after"; }
function* underCatch(): any { try { for (;;) { try { yield 1; } finally { log.push("f"); break; } } throw new Error("own"); } catch (e: any) { yield "caught " + e.message; } yield "after"; }
async function* asyncBreaks(): any { for (;;) { try { yield 1; return "x"; } finally { log.push("f"); break; } } yield "after"; }
async function* asyncContinues(): any { for (let i = 0; i < 3; i++) { try { await 0; yield i; } finally { log.push("f" + i); if (i < 2) continue; } } yield "after"; }
async function* asyncInner(): any { for (;;) { try { try { return 1; } finally { await 0; yield 2; } } finally { log.push("f"); break; } } yield "after"; }
async function plain(): Promise<any> { for (;;) { try { await Promise.reject(new Error("x")); } finally { log.push("f"); break; } } return "after"; }
const steps: Record<string, (it: any) => any[]> = {
  next: (it) => [it.next(), it.next(), it.next(), it.next(), it.next()],
  return: (it) => [it.next(), it.return("r"), it.next(), it.return("s"), it.next()],
  throw: (it) => [it.next(), it.throw(new Error("e")), it.next(), it.next(), it.next()],
};
async function main() {
  for (const step in steps) {
    for (const g of [breaks, continues, labeled, innerSuspended, inSwitch, twice, underCatch, asyncBreaks, asyncContinues, asyncInner]) {
      log.length = 0;
      let out: any;
      try { out = await Promise.all(steps[step](g())); } catch (e: any) { out = "threw " + e.message; }
      console.log(step, g.name, JSON.stringify(out), log.join());
    }
  }
  log.length = 0;
  console.log(await plain(), log.join());
}
main();
