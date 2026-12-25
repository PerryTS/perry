fix(cjs): `require("/missing/file.mjs")` inside `try` throws `MODULE_NOT_FOUND` at run time; it stopped the build. An exported enum named `__esModule` counts as that export of a required ES module.
