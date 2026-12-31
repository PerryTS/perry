export const log: string[] = [];
export function flush(label: string): void {
  console.log(label, log.join(" "));
  log.length = 0;
}
