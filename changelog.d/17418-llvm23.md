- **Perry now builds against LLVM 23.** perry-codegen and perry-gc-effects bind
  llvm-sys 231 (inkwell `llvm23-1`), and CI, the release images and the build
  scripts provision LLVM 23.1 on every platform (`setup-llvm23`, apt.llvm.org
  `llvm-23-dev`, Alpine `llvm23`, the official 23.1.7 Windows tarball,
  Homebrew `llvm`). LLVM 22 is no longer supported: release/22.x miscompiles an
  integer subtraction reduction that LoopUnroll splits into parallel
  accumulators (`s = (s - u[i & 63]) | 0` over 64 elements gave -32 instead of
  -2080), fixed upstream in llvm/llvm-project#210957 and shipped in every 23.1
  release. Keeping LLVM 23 also keeps that unrolling, so integer reduction loops
  stay at full speed. Set `LLVM_SYS_231_PREFIX` where `LLVM_SYS_221_PREFIX` was
  set before.
