**Fix:** a `for...of` over numbers no longer makes the compiler panic when its counter is a variable of the module, which happens in a module that waits at the top level.
