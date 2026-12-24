// The only RegExp producer is inside a closure body.
const words = ["αβ", "12", "é"];
const tests = words.map((word) => new RegExp("^\\p{" + "L" + "}+$", "u").test(word));
console.log(tests.join(","));
