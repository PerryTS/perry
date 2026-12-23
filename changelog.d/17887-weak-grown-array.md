### Fixed

- A WeakMap, WeakSet, WeakRef or FinalizationRegistry keeps an array that grew after it was added. A collection could drop the entry, clear the WeakRef or run the cleanup callback while the program still held the array. A weak Node-API reference follows such an array too.
