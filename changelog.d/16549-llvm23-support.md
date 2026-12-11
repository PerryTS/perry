- **Ready for LLVM 23.** The default toolchain stays LLVM 22, but the compiler
  now also builds and compiles native programs when perry-codegen is bound to
  LLVM 23 (llvm-sys 231, inkwell `llvm23-1`). LLVM 23 removed the
  `default<Os>`/`default<Oz>` pipelines, which aborted every native compile at
  Perry's default `-Os`; on 23 the size levels run `default<O2>` over the
  `optsize`/`minsize` attributes Perry already writes. The cold-path,
  stack-check and native-home passes recognise LLVM 23's split
  `UncondBr`/`CondBr` opcodes. The build refuses an llvm-sys whose bound LLVM
  major differs from the LLVM it found (llvm-sys 221 accepted LLVM 23 and
  misread its opcodes), instead of linking the two.
