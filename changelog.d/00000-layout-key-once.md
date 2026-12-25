**A program's layout plan and its import edges are read once per build**, not once per module: the object-cache key
takes one digest of the plan, and option preparation resolves each import edge once. The generated code is unchanged.
