#pragma once
#include "llvm/Pass.h"
/// The passes of `dead_words.cpp`: the first stands in for LLVM's local stack
/// slot allocation, the second goes in ahead of frame lowering, the third
/// right behind it.
llvm::Pass *perryLocalSlots();
llvm::Pass *perryDeadWalkWords();
llvm::Pass *perryDeadFrameGaps();
/// The checker of `owner_check.cpp`, in front of the passes that remove phis.
llvm::Pass *perryOwnerCheck();
/// `owner_marks.cpp`, in front of the checker.
llvm::Pass *perryOwnerMarks();
