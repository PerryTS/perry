// A class whose body reads `exports` is still reachable as a named export.
import pk from "./fixtures/class-named-export/index.cjs";
console.log(pk());
