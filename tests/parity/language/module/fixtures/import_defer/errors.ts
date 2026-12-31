import { log } from "./log.ts";
const seen: unknown[] = [];
/** Logs the reason of the error and which distinct error it is. */
export function caught(label: string, run: () => unknown): void {
  try {
    run();
    log.push(label + "=none");
  } catch (e) {
    if (!seen.includes(e)) seen.push(e);
    log.push(label + "=" + (e as any).reason + "#" + seen.indexOf(e));
  }
}
