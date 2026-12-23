### Fixed

- In `async` functions and generators, a `finally` finishes the completion it was entered with. An error that was already caught no longer comes back from a later `finally` that awaits, code after a `finally` nested in a `finally` runs, and an error thrown by a `finally` reaches the enclosing `catch` (Refs #17554).
