### A collection no longer aborts with "RefCell already borrowed"

After an evacuation the collector walked the malloc list under a borrow while it rewrote each object's references. Checking a malloc-resident child could build the malloc registry, which borrows the same state mutably, and the process aborted. The walk now borrows once per step and holds no borrow while it rewrites.
