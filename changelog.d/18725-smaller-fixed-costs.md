### Performance
- On Linux a garbage collection no longer reads the program's arguments and environment as if they could name objects. Its cost no longer changes with the size of the environment.
- A collection skips a table of array shapes that has no entry. It read all of it each time.
- The sweep after a full collection visits only pages that hold objects.
- The stack scan leaves a word that can be neither an address nor an object at once.
