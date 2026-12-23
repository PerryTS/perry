export const n = "exported";
export let count = 1;
export function twice(value: number): number {
  count++;
  return value * 2;
}
