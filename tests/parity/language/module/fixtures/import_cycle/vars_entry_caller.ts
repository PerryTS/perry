import { load, save } from "../../test_gap_import_cycle_vars_entry.ts";

save("early");
console.log("caller", load());
