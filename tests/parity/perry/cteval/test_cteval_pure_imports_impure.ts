import { SNAP } from "./fixtures/pure_over_impure.ts";
import { STARTED, LIST } from "./fixtures/impure.ts";
console.log(SNAP.t === STARTED, SNAP.list === LIST, typeof SNAP.t, Date.now() - STARTED < 60000);
