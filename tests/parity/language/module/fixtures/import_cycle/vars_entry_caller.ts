import { load, save } from "../../import-cycle-vars-entry.ts";

save("early");
console.log("caller", load());
