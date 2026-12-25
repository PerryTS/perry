Native mode: `0 / n * x` stays NaN when `n` is 0. LLVM before 23.1.8 loses that NaN, so the numerator is hidden from it.
