// Warm the main realm before starting workers. Array and Map permit named
// additions, so reads through fresh instances observe each realm's own prototypes.
// Indexed Array properties and additions to Object.prototype are locked.
import { parallelMap, spawn } from "perry/thread";

type Markers = { mainOwner?: string; agentOwner?: string };

function checkLocks(): void {
  let refused = 0;
  try {
    (Array.prototype as any)[4] = "forbidden";
  } catch (e) {
    if (e instanceof TypeError) refused++;
  }
  try {
    (Object.prototype as any)[5] = "forbidden";
  } catch (e) {
    if (e instanceof TypeError) refused++;
  }
  if (refused !== 2) throw new Error("unprotected realm prototype");
}

checkLocks();
(Array.prototype as Markers).mainOwner = "mainArr";
(Map.prototype as Markers).mainOwner = "mainMap";
console.log("main:", ([] as Markers).mainOwner, (new Map() as Markers).mainOwner);

function agentProbe(tag: number): string {
  checkLocks();
  const leakArr = String(([] as Markers).mainOwner);
  const leakMap = String((new Map() as Markers).mainOwner);
  (Array.prototype as Markers).agentOwner = "arr" + tag;
  (Map.prototype as Markers).agentOwner = "map" + tag;
  const ownArr = String(([] as Markers).agentOwner);
  const ownMap = String((new Map() as Markers).agentOwner);
  return leakArr + "/" + leakMap + "/" + ownArr + "/" + ownMap;
}

const EXPECTED_SPAWN = "undefined/undefined/arr1/map1";
const spawned = await spawn((): string => agentProbe(1));
console.log("spawn agent:", spawned, "match:", spawned === EXPECTED_SPAWN);

// Many agents at once, all given the same input, so every worker realm must
//    reach the same answer.
const EXPECTED_MAPPED = "undefined/undefined/arr2/map2";
const mapped = parallelMap([2, 2, 2, 2], (n: number): string => agentProbe(n));
let allMatch = true;
for (let i = 0; i < mapped.length; i++) {
  if (mapped[i] !== EXPECTED_MAPPED) allMatch = false;
}
console.log("parallelMap count:", mapped.length, "allMatch:", allMatch);

const mainArray = [] as Markers;
const mainMap = new Map() as Markers;
console.log("main after:", mainArray.mainOwner, mainMap.mainOwner, mainArray.agentOwner, mainMap.agentOwner);
