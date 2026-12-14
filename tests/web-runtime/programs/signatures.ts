// wasm32 rejects a call whose signature differs from its callee's: each form
// here crosses a boundary where codegen once spelled a pointer as i64.
import { compareVersions, getExePath } from "perry/updater";
import { util } from "./signatures-lib.ts";

let stored = 1;
const box = {
    get value() { return stored; },
    set value(next: number) { stored = next; },
};
box.value = 41;
console.log(box.value + 1);
console.log(util.arrow(), util.wrap("x"));
console.log(compareVersions("1.0.0", "1.1.0"), typeof getExePath());
