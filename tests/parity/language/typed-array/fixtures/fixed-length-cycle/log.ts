export const log: string[] = [];
let ticks: number[][] = [];
export function tick(i: number): number { ticks.push([i, i + 1]); if (ticks.length > 50) ticks = []; return i & 1; }
export const run = (name: string, f: (from: number, n: number) => any): void => {
  for (const [from, n] of [[0, 3], [1000, 3], [6000, 2], [0, 0]]) { let r: any; try { r = f(from, n); } catch (e) { r = (e as Error).name; } log.push(name + " " + from + " " + n + ": " + r); }
};
