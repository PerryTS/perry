- **perry/ui and node:http programs link on Windows without LLVM installed.**
  Perry read the Windows archives through `llvm-ar` and `llvm-nm`, because they
  hold import members its own reader did not know. Without those tools a
  perry/ui program failed with LNK1227, and an http program with "needs
  perry_stdlib.lib, but that archive is not linked". Perry now reads the
  archives itself and writes the trimmed UI archive with the `lib.exe` that
  comes with `link.exe` (#14960).
