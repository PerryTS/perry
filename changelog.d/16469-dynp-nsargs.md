### Fixed

- A call through a module namespace (`ns.f(...)`, with a spread, behind an `export * as` name, or with an uppercase namespace name) passes the namespace object as `this` and gives the callee all its `arguments`. `arguments` used to miss the arguments of the declared parameters, and `this` was `undefined`. A name bound by `export * as ns` is now the same object as `import * as ns` of that module.
