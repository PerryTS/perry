import { log } from "./log.ts";
/** The value of the read, or the name of the error that it throws. */
export function read(label: string, get: () => unknown): void {
  try {
    log.push(label + "=" + String(get()));
  } catch (e) {
    log.push(label + "=" + (e as Error).name);
  }
}
