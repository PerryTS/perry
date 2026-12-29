Fixed a wrong value with whole-program facts in three places: `Symbol.toStringTag`
of a module namespace (some computed keys are not covered), the functions handed
to a thenable's `then` (they return undefined), and a built-in member read on an
object whose prototype may be null. `import()` in a program with a top-level
`await` resolves through an exported `then`.
