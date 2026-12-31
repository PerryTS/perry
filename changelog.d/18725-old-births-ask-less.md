### Performance
- A program whose objects and buffers go to the old part of the heap no longer asks at every allocation whether a collection is due: the collector says how many bytes may still be allocated before the answer can change.
- A garbage collection that runs while no full collection is open does none of the work that is only for the marker of a full collection.
