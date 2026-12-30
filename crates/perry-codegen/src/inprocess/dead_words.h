#pragma once
#include "llvm/Pass.h"
/// The passes of `dead_words.cpp`: the first goes in ahead of frame lowering,
/// the second right behind it.
llvm::Pass *perryDeadWalkWords();
llvm::Pass *perryDeadFrameGaps();
