// Every Readable.from stream has the same own keys, not only the first one.
// The hook names stay out of this source: a program that names them takes
// another path.
import { Readable } from "node:stream";
for (const name of ["first", "second", "third"]) {
  console.log(name, Object.keys(Readable.from(["x"])).join());
}
