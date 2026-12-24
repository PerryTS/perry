// The same in a program that keeps the module loader: a JSON file deleted from `require.cache` is read again.
import reload from "./fixtures/json-expression/reload.cjs";
import array from "./fixtures/json-expression/bare.cjs";
const { first, same, reloaded, computed } = reload as any;
console.log(first, same.join(), reloaded.join(), computed("array.json"), JSON.stringify(array));
