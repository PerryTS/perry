// The marks of rule R-OWNER-WORD (`owner_words.rs`) in machine code.
//
// A mark is born as an empty inline assembly with a side effect. The passes
// that move machine code leave it where it is: MachineLICM takes a FAKE_USE of
// a value from outside a loop for loop-invariant code and moves it to the
// preheader, and the loop is then without its owner. Behind the last of those
// passes, in front of the ones that remove the phis, each mark becomes a
// FAKE_USE. The register allocator then keeps the value in a register or in
// its spill slot, and no reload is made for the mark alone.

#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/InlineAsm.h"

#include "dead_words.h"

using namespace llvm;

namespace {

// `owner_words.rs`, MARK.
constexpr StringLiteral MARK = "perry.owner";

class OwnerMarks : public MachineFunctionPass {
public:
  static char ID;
  OwnerMarks() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry owner word marks"; }
  void getAnalysisUsage(AnalysisUsage &usage) const override {
    usage.setPreservesCFG();
    MachineFunctionPass::getAnalysisUsage(usage);
  }

  bool runOnMachineFunction(MachineFunction &MF) override {
    const TargetInstrInfo *TII = MF.getSubtarget().getInstrInfo();
    bool changed = false;
    for (MachineBasicBlock &block : MF)
      for (MachineInstr &mi : make_early_inc_range(block)) {
        if (!mi.isInlineAsm() ||
            !StringRef(mi.getOperand(InlineAsm::MIOp_AsmString).getSymbolName()).contains(MARK))
          continue;
        for (const MachineOperand &op : mi.operands())
          if (op.isReg() && op.isUse() && op.getReg().isVirtual())
            BuildMI(block, mi, mi.getDebugLoc(), TII->get(TargetOpcode::FAKE_USE))
                .addReg(op.getReg(), getRegState(op) & ~RegState::Kill, op.getSubReg());
        mi.eraseFromParent();
        changed = true;
      }
    return changed;
  }
};

char OwnerMarks::ID = 0;

} // namespace

llvm::Pass *perryOwnerMarks() { return new OwnerMarks(); }
