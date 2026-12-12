GC: a copying minor places each copy with bump cursors it holds for the minor
(R-COPY-BUMP). A survivor copy bumps the inactive survivor arena's current
block in place, writing the block offset and the arena's allocated bytes back at
every copy; a promoted copy takes the promotion extent or bumps the old arena's
current block. A block change, an oversized (16 KiB and up) or odd-sized copy
takes the old allocator unchanged, so every copy lands at the address it did
before and every allocation counter reads the same. The destination header is
written once, as the source word with its flags and age patched. The layout
funnel runs only for arrays that carry an element-shape proof, and the move
hook only for the types whose descriptor names one (a bitset derived from the
type table at compile time). On gchostile `fragment` this cuts 3.4e9 of 81.4e9
instructions (-4.2%) with the same collection counts and peak RSS.
