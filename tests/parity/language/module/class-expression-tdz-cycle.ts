// A module in an import cycle runs before the module that exports the class
// expression: each read of the imported class throws until that has run.
import { Box, makeBox } from "./fixtures/class_expression_tdz/owner.ts";
import { reads } from "./fixtures/class_expression_tdz/reader.ts";
reads("late");
console.log("main", new Box().x, Box.count, makeBox().x);
