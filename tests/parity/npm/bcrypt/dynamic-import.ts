// A package that Perry implements itself, from `import()` inside a function:
// the await yields its namespace.
async function load() {
  const namespace = await import("bcrypt");
  return namespace;
}

const namespace = await load();
console.log(typeof namespace, namespace === null);
