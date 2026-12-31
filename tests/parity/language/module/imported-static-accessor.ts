// A static property of an imported class is read and updated as what it is now:
// a field that replaced an accessor, an accessor defined later, or nothing.
import { A } from "./fixtures/imported_static_accessor.ts";
console.log(A.k, A.k++, ++A.k, A.k);
Object.defineProperty(A, "plain", { get() { return 5; }, set(v) { console.log("set", v); }, configurable: true });
console.log(A.plain, A.plain++, ++A.plain, A.plain);
delete (A as any).plain;
console.log(A.plain);
