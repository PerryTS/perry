refactor(runtime): a method call on a promise reads the member and calls it. The dispatcher by name had answers of its own for `then`, `catch`, `finally`, an own member and a member of a subclass.
