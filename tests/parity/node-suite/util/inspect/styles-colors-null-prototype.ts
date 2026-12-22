// util.inspect.styles and util.inspect.colors are null-prototype tables.
import util from "node:util";

console.log("styles proto null:", Object.getPrototypeOf(util.inspect.styles) === null);
console.log("colors proto null:", Object.getPrototypeOf(util.inspect.colors) === null);
console.log("styles keys:", Object.keys(util.inspect.styles).join(","));
console.log("colors bold:", util.inspect.colors.bold);
console.log("styles number:", util.inspect.styles.number, "toString" in util.inspect.styles);
console.log(util.inspect(util.inspect.colors).split("\n")[0]);
