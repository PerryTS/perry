#pragma once
#include "llvm/Pass.h"
/// The pass of `dead_words.cpp`, to be added before frame lowering.
llvm::Pass *perryDeadWalkWords();
