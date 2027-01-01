#pragma once
#include "llvm/Pass.h"
/// The passes of `dead_words.cpp`: the first goes in ahead of frame lowering,
/// the second right behind it.
llvm::Pass *perryDeadWalkWords();
llvm::Pass *perryDeadFrameGaps();
/// The checker of `owner_check.cpp`, in front of the passes that remove phis.
llvm::Pass *perryOwnerCheck();
/// `owner_marks.cpp`, in front of the checker.
llvm::Pass *perryOwnerMarks();
