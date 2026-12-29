import { compareVersions } from "perry/updater";

declare function perry_updater_compare_versions(current: string, candidate: string): number;

// The number parameter gives the function a body for other callers, where the
// texts are not proven to be texts.
function compare(tag: number, current: string, candidate: string): number {
  return perry_updater_compare_versions(current, candidate) + (tag === 0 ? 0 : 0);
}

console.log(compareVersions("1.2.3", "1.3.0"));
console.log(compare(0, "1.2.3", "1.3.0"));
console.log(compare("x" as any, "1.2.3", "1.3.0"));
console.log(compare("x" as any, "1.3.0", "1.2.3"));
