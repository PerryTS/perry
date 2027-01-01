The registry of `Response`, `Headers` and other fetch objects no longer raises its own collection trigger at every collection: a loop that creates them keeps a constant amount of memory.
