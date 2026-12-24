// A JSON file under `src/` with the name of a published module is not its source.
import * as index from "json-sources";
import * as one from "json-sources/one";
import * as two from "json-sources/two";
console.log(index.from, one.from, two.from);
