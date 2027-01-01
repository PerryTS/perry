### Fixed
- The store of an `AsyncLocalStorage` that only a pending promise reaction, a snapshot or an async resource holds is no longer freed by a full collection that runs beside the program.
