### codegen: functions that hold a loop are optimized for speed, the rest for size

- Native application code was compiled at `-Os`, and every function carried `optsize`. A function whose control-flow
  graph has a cycle once Perry's own inlining is done now loses `optsize` before the optimizer runs, and the native
  unit runs LLVM's `O2` pipeline; every other function keeps `optsize` and is optimized for size as before. The
  structure decides: no name list, no profile. `-Oz` (`minsize`), explicit `PERRY_LL_OPT_LEVEL` levels and
  WebAssembly are unchanged.
- oxipng (8 inputs): -2.85% cycles, -0.70% instructions, every input faster (Web -6.6%). jpeg-js decode -0.8%.
  AWFY, 14 programs: -0.65% cycles in total; Sieve -8%, NBody -2.5%, Queens -2.4%. Bounce is +5.7% with the same
  instructions (+0.03%): the loop gets LLVM's loop block alignment, and on that loop the layout costs more branch
  misses and op-cache misses. Richards +1.1% at -0.42% instructions, also placement only.
- Executable sections: oxipng +0.17%, jpeg +0.04%, AWFY +0.03%, hello unchanged.
