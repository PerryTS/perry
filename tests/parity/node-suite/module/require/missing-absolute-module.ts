// A require() inside try of an absolute path that names no file is an error the
// program catches, whatever the extension; it must not stop the build.
import results from "./fixtures/missing-absolute.cjs";
console.log(results);
