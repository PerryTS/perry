// A GC stress run: its switches (the one list, scripts/gc/stress.env), and the collections it made.
import fs from 'node:fs';

export const gcStress = Object.fromEntries(
  fs.readFileSync(new URL('../../../scripts/gc/stress.env', import.meta.url), 'utf8')
    .trim().split('\n').map(line => line.split('=')));

/** Young and full collections, from the `[poison]` line each thread prints when it ends. */
export function collections(stderr) {
  const count = { youngs: 0, fulls: 0 };
  for (const [, youngs, fulls] of stderr.matchAll(/^\[poison\] freed_cells=.* youngs=(\d+) fulls=(\d+)/gm)) {
    count.youngs += Number(youngs);
    count.fulls += Number(fulls);
  }
  return count;
}
