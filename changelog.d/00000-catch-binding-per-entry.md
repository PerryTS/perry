In a generator or async function, a closure that captures a `catch` parameter
in a loop keeps the value of its own entry. It read the last entry's value when
the `try` statement contained a `yield` or `await`.
