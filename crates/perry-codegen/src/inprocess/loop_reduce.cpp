// Loop strength reduction for the loops that hold no address.
//
// Code for a scan target runs without LLVM's own `loop-reduce`
// (`linker::base_rewrite_off_options`): it may replace the base of an address
// by another value, and the collector finds an object only by a word inside
// it. The transform is dangerous through one thing alone. It splits the
// expressions of a loop into sums of registers of its choice, so a sum that
// contains an address may leave `address - 8` as the only register. A loop
// with no address in any expression has nothing it could hide, and only this
// pass folds the recurrences of an unrolled integer loop: sixteen steps of
// `h * 31 + j` are one multiplication by 31^16 with it, sixteen without.
//
// So LLVM's pass runs here, unchanged, on the loops where it can meet no
// address (`holdsNoAddress`), and on no other loop.

#include "llvm-c/Core.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/ScalarEvolution.h"
#include "llvm/Analysis/ScalarEvolutionExpressions.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/Module.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Transforms/Scalar/LoopPassManager.h"
#include "llvm/Transforms/Scalar/LoopStrengthReduce.h"

using namespace llvm;

namespace {

/// Whether `leaf`, a value scalar evolution does not look into, may be the
/// address of a heap object, plain or in a box. A constant is not, nor is a
/// stack slot, nor an integer too narrow for an address, nor a converted
/// number.
bool leafMayBeAddress(const Value *leaf, const DataLayout &layout) {
  if (isa<Constant>(leaf) || isa<AllocaInst>(leaf))
    return false;
  Type *type = leaf->getType();
  if (type->isIntegerTy())
    return type->getIntegerBitWidth() >= layout.getPointerSizeInBits() &&
           !isa<FPToSIInst>(leaf) && !isa<FPToUIInst>(leaf);
  return true;
}

/// Whether no expression of `loop` contains an address. Loop strength
/// reduction builds its registers from the expressions of values the loop
/// computes or reads, so this is every value it can take apart.
bool holdsNoAddress(const Loop &loop, ScalarEvolution &evolution, const DataLayout &layout) {
  auto harmless = [&](Value *value) {
    Type *type = value->getType();
    if (!evolution.isSCEVable(type) || isa<Constant>(value))
      return true;
    if (type->isIntegerTy() && type->getIntegerBitWidth() < layout.getPointerSizeInBits())
      return true;
    return !SCEVExprContains(evolution.getSCEV(value), [&](const SCEV *part) {
      const auto *leaf = dyn_cast<SCEVUnknown>(part);
      return leaf && leafMayBeAddress(leaf->getValue(), layout);
    });
  };
  for (BasicBlock *block : loop.blocks())
    for (Instruction &instruction : *block) {
      if (!harmless(&instruction))
        return false;
      for (Value *operand : instruction.operands())
        if (!harmless(operand))
          return false;
    }
  return true;
}

struct ReduceAddressFreeLoops : PassInfoMixin<ReduceAddressFreeLoops> {
  unsigned *reduced;
  explicit ReduceAddressFreeLoops(unsigned *reduced) : reduced(reduced) {}
  PreservedAnalyses run(Loop &loop, LoopAnalysisManager &analyses,
                        LoopStandardAnalysisResults &results, LPMUpdater &updater) {
    const DataLayout &layout = loop.getHeader()->getDataLayout();
    // The pass also follows a value out of the loop, into addresses computed
    // behind it, but not through a phi. In LCSSA form (which the adaptor makes)
    // every value leaves through one.
    if (!holdsNoAddress(loop, results.SE, layout) || !loop.isLCSSAForm(results.DT))
      return PreservedAnalyses::all();
    ++*reduced;
    return LoopStrengthReducePass().run(loop, analyses, results, updater);
  }
};

} // namespace

/// Runs the pass on `moduleRef`; returns on how many loops. A function without
/// such a loop is not touched.
extern "C" unsigned perry_llvm_reduce_address_free_loops(void *machineRef,
                                                         LLVMModuleRef moduleRef) {
  LoopAnalysisManager loops;
  FunctionAnalysisManager functions;
  CGSCCAnalysisManager components;
  ModuleAnalysisManager modules;
  PassBuilder builder(static_cast<TargetMachine *>(machineRef));
  builder.registerModuleAnalyses(modules);
  builder.registerCGSCCAnalyses(components);
  builder.registerFunctionAnalyses(functions);
  builder.registerLoopAnalyses(loops);
  builder.crossRegisterProxies(loops, functions, components, modules);

  unsigned reduced = 0;
  FunctionPassManager passes;
  passes.addPass(createFunctionToLoopPassAdaptor(ReduceAddressFreeLoops(&reduced)));
  for (Function &function : *unwrap(moduleRef)) {
    if (function.isDeclaration())
      continue;
    auto &info = functions.getResult<LoopAnalysis>(function);
    if (!info.empty()) {
      auto &evolution = functions.getResult<ScalarEvolutionAnalysis>(function);
      const DataLayout &layout = function.getDataLayout();
      bool any = false;
      for (Loop *loop : info.getLoopsInPreorder())
        any = any || holdsNoAddress(*loop, evolution, layout);
      if (any)
        passes.run(function, functions);
    }
    // The analyses of one function at a time.
    functions.clear(function, function.getName());
  }
  return reduced;
}
