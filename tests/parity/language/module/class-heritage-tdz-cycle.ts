// A module in an import cycle runs before the module that exports the
// superclass: a class that extends it there throws until that has run.
import { Base } from "./fixtures/class_heritage_tdz/owner.ts";
import { derives } from "./fixtures/class_heritage_tdz/reader.ts";
derives("late");
console.log("main", new Base().x);
