- **`import defer` follows the specification in a program with top-level await.**
  The modules with top-level await below a deferred module now run together with
  the importer, and `import.defer()` waits for them. A read of the deferred
  namespace then evaluates the rest. Before, the asynchronous modules never ran
  and every read threw `TypeError: Deferred module is not ready`. A module that
  is requested by both `import defer` and `import` now runs where the `import`
  stands.
  A refused write to a deferred namespace no longer evaluates its module.
