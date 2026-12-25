A loop that awaits or yields uses the values of the current iteration (#18298):

- `for...of` over typed functions, a `for` or `while` loop with a typed function in it, and a `var` function that a generator changes called an earlier iteration's function when the body of the loop suspended. The wrong function's code ran with the current function's captured variables, so it could also crash.
- `for...in` with an `await` or a `yield` in its body read wrong keys after the first one, or ended early, when the object got its keys at run time.
