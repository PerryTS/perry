`t.refresh()` in the callback of its own `setTimeout`, or in a microtask of it, arms the timer again, as in Node. It did nothing there.
