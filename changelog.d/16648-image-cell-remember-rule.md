GC: a CTEVAL program image cell is a root of a full collection or a moving
rewrite only while it is remembered. A full no longer walks every program
cell (each full visited every program Array without a shared-keys flag); a
shape stamp onto a record that needs a carrier remembers the cell, as a
collectable store already did. Bulk Array/object slot rewrites (`fill`,
`reverse`, ...) on an image cell now replay the barrier (a program Array
filled with a young object lost it at the next minor), and an image->image
store no longer probes the malloc registry.
