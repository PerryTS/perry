- **`super(message)` defines `message`.** An Error subclass's `super(message)`
  installs `message` as an own non-enumerable data property by definition, so
  an inherited `message` setter on the subclass prototype no longer runs
  (#16411).
