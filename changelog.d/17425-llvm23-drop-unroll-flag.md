- **Integer reduction loops are fast again.** The LLVM 22 workaround that
  turned off LoopUnroll's parallel reductions (`-unroll-add-parallel-reductions=false`)
  was keyed on a `perry_llvm23` cfg that the move to LLVM 23 (#17418) removed,
  so every build passed it and a wrapping sum over a `Uint32Array` slowed from
  about 0.18 to 0.25 ns per element. Perry links only LLVM 23, whose LoopUnroll
  joins subtraction accumulators correctly (llvm/llvm-project#210957), so the
  option is gone and a test keeps it from coming back.
