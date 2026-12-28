- **Native files: a function with a rare slow path is inlined when LLVM finds
  its cost low enough.** LLVM merged a private function with its only caller
  first, whatever the size, and the caller then stayed a call in every loop.
  Perry counted statements to find small callers of this kind. Now LLVM first
  decides about all native functions as if others could call them, by its own
  limit, which also finds callers that are not quite small.
