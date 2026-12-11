FinalizationRegistry cleanup no longer costs time quadratic in the number of
registered cells. Whether a cell is still registered is now a state on the
cell itself: delivering a cleanup job and `unregister` remove a cell with one
write instead of copying the whole registry, and the registry drops removed
cells in a rebuild once they are half of it. A program that registered 600k
objects spun for minutes and grew to 12 GB after its work before it could
exit; delivering its cleanup jobs now takes about 0.3 s and the process exits.
`unregister` no longer allocates. A cleanup callback that unregisters another
cell whose callback is already queued now cancels that callback, as in node.
