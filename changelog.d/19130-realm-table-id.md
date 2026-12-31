perry now refuses runtime and stdlib archives that were built with other
realm tables than the compiler, and names both table ids, both files and the
command that rebuilds them together. Archives from before this change are
refused as well. The compiler tables no longer contain source positions, so
most runtime edits leave them unchanged, and the table id is part of the
object cache key.
