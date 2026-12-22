// InternalizeJSONProperty visits the decimal key "1" after the callback
// for "0" replaces its data property with a getter.
const parsed = JSON.parse("[3,5]", function (this: any, key, value) {
  if (key === "0") {
    Object.defineProperty(this, "1", {
      configurable: true,
      enumerable: true,
      get() { return 7; },
    });
  }
  if (key === "1") console.log("index", typeof key, key, value);
  return value;
});
console.log("result", parsed.join());
