// A destructured require at the bottom of a file still binds for the class above it.
import pk from "./fixtures/destructured-require-after-class/index.cjs";
console.log(pk());
