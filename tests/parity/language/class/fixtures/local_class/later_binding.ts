// Values a build can make ahead of time: classes and instances that hold a
// binding of the function that made them.
export function counter(start: number) {
  class Counter { next() { count += step; return count; } get value() { return count; } static peek() { return count; } }
  let count = start; const step = start + 1;
  return { Counter, one: new Counter(), read: () => count, write: (v: number) => { count = v; } };
}
export const first = counter(1);
export const second = counter(10);
export function table(rows: number[]) {
  const made: any[] = [];
  for (const row of rows) { class Row { get() { return [row, cell]; } add(v: number) { cell.list.push(v); return cell.list.length; } } const cell = { list: [row] }; made.push(new Row()); }
  return made;
}
export const rows = table([1, 2, 3]);
function frozen(n: number) { class P { static make() { return new P(); } get() { return base; } } Object.freeze(P); const base = [n]; return P; }
export const P1 = frozen(1), P2 = frozen(2);
