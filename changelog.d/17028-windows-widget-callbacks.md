Windows and watchOS widgets keep their callbacks as GC roots; Toggle passes a boolean there, rich text onChange fires on Windows, and setting a value from the program no longer calls onChange.
