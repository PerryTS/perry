import { CYCLE_KEY } from "./import_const_cycle_a.ts";
export let seen = "nothing";
try {
  seen = CYCLE_KEY;
} catch (e) {
  seen = String(e);
}
