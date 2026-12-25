// `import.meta` alone, here in a function, makes the entry an ES module (#18079).
function url() { return typeof import.meta.url; }
process.nextTick(() => console.log("tick", url()));
Promise.resolve().then(() => console.log("promise"));
