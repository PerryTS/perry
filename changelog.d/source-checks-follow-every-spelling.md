- fix: `perry.permissions`, `perry.allowedHosts` and `--lockdown` judge a function
  wherever a module takes it from: imports, `require`, `import()`, other names,
  destructuring, re-exports and the global object. Every module of the standard library has
  a permission, and a package that needs one more than before is named by the build.
