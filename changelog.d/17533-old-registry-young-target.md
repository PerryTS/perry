A `FinalizationRegistry` that has been promoted to the old generation now
reports a young target that dies in a copying minor collection. The minor left
that cell's target slot pointing into the space it had just freed, and the next
full collection could take a new object at the same address for the target, so
the cleanup callback never ran. This made the moving-GC guest resource check
(`run-resources-moving`) drop one owner too few.
