- **`import()` rejects when the imported module throws.** In a program without
  top-level await, a dynamic import of a compiled module whose body throws
  threw out of the `import()` call instead of returning a rejected promise, so
  `import("./m.js").catch(...)` inside a function never ran its handler. The
  module's cached evaluation error now rejects the promise, on every import.
