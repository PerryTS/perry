// The words a finished walk leaves in its frame (rule R-WALK-END).
//
// The collector reads the native stack and the callee-saved registers of a
// suspended frame word by word. The register allocator never empties a
// register or spill slot whose value is dead, so a frame that walked an array
// and runs on keeps the array reachable. Only the allocator knows where the
// words are; this pass runs right behind it, while spill slots are still
// frame indices.
//
// Compiled code marks the points where a walk is over with an empty inline
// asm (`MARK`). At a mark the pass empties every callee-saved register and
// every spill slot that the function may have written since the last mark
// (`dirty`, a forward union over the paths) and that is dead there (backward
// liveness). Only dead words are written, so no value moves and nothing is
// spilled for it. A caller-saved register needs nothing: it is dead across the
// call that reaches a collection.

#include "llvm/ADT/BitVector.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/CodeGen/LivePhysRegs.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetRegisterInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/DataLayout.h"

#include "dead_words.h"

using namespace llvm;

namespace {

constexpr StringLiteral MARK = "perry.walk.end";

class DeadWalkWords : public MachineFunctionPass {
public:
  static char ID;
  DeadWalkWords() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry dead walk words"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    SmallVector<MachineInstr *> marks;
    for (MachineBasicBlock &block : MF)
      for (MachineInstr &instr : block)
        if (instr.isInlineAsm() &&
            StringRef(instr.getOperand(InlineAsm::MIOp_AsmString).getSymbolName()).contains(MARK))
          marks.push_back(&instr);
    if (marks.empty())
      return false;
    const auto &TRI = *MF.getSubtarget().getRegisterInfo();
    const auto &TII = *MF.getSubtarget().getInstrInfo();
    const MachineRegisterInfo &MRI = MF.getRegInfo();
    MachineFrameInfo &frame = MF.getFrameInfo();

    // The words: whole callee-saved registers this function writes, then the
    // spill slots of at least a pointer's size.
    SmallVector<MCRegister> regs;
    for (const MCPhysReg *reg = MRI.getCalleeSavedRegs(); reg && *reg; ++reg)
      if (!MRI.isReserved(*reg) && MRI.isPhysRegModified(*reg))
        regs.push_back(*reg);
    const unsigned pointer = MF.getDataLayout().getPointerSize();
    SmallVector<int> slots;
    DenseMap<int, unsigned> slotAt;
    for (int index = 0, end = frame.getObjectIndexEnd(); index < end; ++index)
      if (frame.isSpillSlotObjectIndex(index) && !frame.isDeadObjectIndex(index) &&
          frame.getObjectSize(index) >= pointer) {
        slotAt[index] = regs.size() + slots.size();
        slots.push_back(index);
      }
    const unsigned words = regs.size() + slots.size();
    if (!words)
      return false;

    // What an instruction does to a slot: anything but one whole store of it
    // counts as a read.
    auto slotsOf = [&](const MachineInstr &instr, auto &&access) {
      int stored = 0;
      Register value = TII.isStoreToStackSlot(instr, stored);
      for (const MachineOperand &operand : instr.operands())
        if (operand.isFI())
          if (auto at = slotAt.find(operand.getIndex()); at != slotAt.end()) {
            bool whole = false;
            if (value && stored == operand.getIndex() && instr.hasOneMemOperand()) {
              auto size = (*instr.memoperands_begin())->getSize();
              whole = size.hasValue() && !size.isScalable() &&
                      int64_t(size.getValue().getFixedValue()) == frame.getObjectSize(stored);
            }
            access(at->second, whole, instr.mayStore());
          }
    };

    // Backward: which slots are read later. A call may leave for each landing
    // pad of its block, whatever the block does behind it.
    std::vector<BitVector> liveIn(MF.getNumBlockIDs(), BitVector(words));
    auto padsOf = [&](const MachineBasicBlock &block, BitVector &live) {
      for (const MachineBasicBlock *next : block.successors())
        if (next->isEHPad())
          live |= liveIn[next->getNumber()];
    };
    auto stepBack = [&](const MachineInstr &instr, const BitVector &pads, BitVector &live) {
      slotsOf(instr, [&](unsigned word, bool whole, bool) {
        if (whole)
          live.reset(word);
        else
          live.set(word);
      });
      if (instr.isCall())
        live |= pads;
    };
    auto liveOut = [&](const MachineBasicBlock &block) {
      BitVector live(words);
      for (const MachineBasicBlock *next : block.successors())
        live |= liveIn[next->getNumber()];
      return live;
    };
    for (bool changed = true; changed;) {
      changed = false;
      for (MachineBasicBlock &block : reverse(MF)) {
        BitVector live = liveOut(block), pads(words);
        padsOf(block, pads);
        for (MachineInstr &instr : reverse(block))
          if (!instr.isDebugInstr())
            stepBack(instr, pads, live);
        if (live != liveIn[block.getNumber()]) {
          liveIn[block.getNumber()] = live;
          changed = true;
        }
      }
    }

    // Forward: which words may have been written since the last mark.
    SmallPtrSet<const MachineInstr *, 8> isMark(marks.begin(), marks.end());
    DenseMap<const MachineInstr *, BitVector> dead, dirtyAt;
    for (MachineInstr *mark : marks) {
      const MachineBasicBlock &block = *mark->getParent();
      BitVector live = liveOut(block), pads(words);
      padsOf(block, pads);
      LivePhysRegs physical(TRI);
      physical.addLiveOuts(block);
      for (const MachineInstr &instr : reverse(block)) {
        if (&instr == mark)
          break;
        if (instr.isDebugInstr())
          continue;
        stepBack(instr, pads, live);
        physical.stepBackward(instr);
        if (instr.isCall())
          for (const MachineBasicBlock *next : block.successors())
            if (next->isEHPad())
              for (const auto &in : next->liveins())
                physical.addReg(in.PhysReg);
      }
      for (unsigned at = 0; at < regs.size(); ++at)
        if (!physical.available(MRI, regs[at]))
          live.set(at);
      live.flip();
      dead[mark] = live;
    }
    std::vector<BitVector> dirtyOut(MF.getNumBlockIDs(), BitVector(words));
    auto stepOn = [&](const MachineInstr &instr, BitVector &dirty) {
      if (isMark.contains(&instr)) {
        dirtyAt[&instr] = dirty;
        dirty.reset(dead[&instr]);
        return;
      }
      for (unsigned at = 0; at < regs.size(); ++at)
        if (instr.modifiesRegister(regs[at], &TRI) && !instr.isCall())
          dirty.set(at);
      slotsOf(instr, [&](unsigned word, bool, bool stores) {
        if (stores)
          dirty.set(word);
      });
    };
    for (bool changed = true; changed;) {
      changed = false;
      for (MachineBasicBlock &block : MF) {
        BitVector dirty(words);
        for (const MachineBasicBlock *from : block.predecessors())
          dirty |= dirtyOut[from->getNumber()];
        // A landing pad is entered from inside its predecessors, so words
        // they emptied later still count: a needless store at worst.
        if (block.isEHPad())
          for (const MachineBasicBlock *from : block.predecessors())
            for (const MachineInstr &instr : *from)
              if (!isMark.contains(&instr))
                stepOn(instr, dirty);
        for (const MachineInstr &instr : block)
          stepOn(instr, dirty);
        if (dirty != dirtyOut[block.getNumber()]) {
          dirtyOut[block.getNumber()] = dirty;
          changed = true;
        }
      }
    }

    for (MachineInstr *mark : marks) {
      BitVector clear = dirtyAt[mark];
      clear &= dead[mark];
      MachineBasicBlock &block = *mark->getParent();
      auto here = std::next(mark->getIterator());
      LivePhysRegs physical(TRI);
      physical.addLiveOuts(block);
      for (const MachineInstr &instr : reverse(block)) {
        if (&instr == mark)
          break;
        if (!instr.isDebugInstr())
          physical.stepBackward(instr);
      }
      DebugLoc line = mark->getDebugLoc();
      // One zero for each size of slot, in a register free at the mark.
      DenseMap<unsigned, std::pair<MCRegister, const TargetRegisterClass *>> zeros;
      for (unsigned word : clear.set_bits()) {
        if (word < regs.size()) {
          // AArch64 preserves the low half of a vector register and clears the
          // whole one; no part of it is live here (`available`).
          MCRegister reg = regs[word];
          if (!TRI.isGeneralPurposeRegister(MF, reg))
            for (MCPhysReg wide : TRI.superregs(reg))
              if (TRI.isTypeLegalForClass(*TRI.getMinimalPhysRegClass(wide), MVT::v2i64))
                reg = wide;
          TII.buildClearRegister(reg, block, here, line);
          continue;
        }
        int slot = slots[word - regs.size()];
        unsigned size = frame.getObjectSize(slot);
        auto &zero = zeros[size];
        if (!zero.second) {
          for (unsigned id = 0; id < TRI.getNumRegClasses(); ++id) {
            const TargetRegisterClass *rc = TRI.getRegClass(id);
            MVT type = size == pointer ? MVT(MVT::i64) : MVT::getVectorVT(MVT::i64, size / 8);
            if (TRI.getSpillSize(*rc) != size || !rc->isAllocatable() ||
                !TRI.isTypeLegalForClass(*rc, type))
              continue;
            for (MCPhysReg reg : TRI.getRawAllocationOrder(*rc, MF))
              if ((size != pointer || TRI.isGeneralPurposeRegister(MF, reg)) &&
                  !MRI.isReserved(reg) && physical.available(MRI, reg) &&
                  !is_contained(regs, MCRegister(reg)) &&
                  !TRI.isCalleeSavedPhysReg(reg, MF)) {
                zero = {reg, rc};
                break;
              }
            if (zero.second)
              break;
          }
          if (!zero.second)
            continue;
          TII.buildClearRegister(zero.first, block, here, line);
        }
        TII.storeRegToStackSlot(block, here, zero.first, false, slot, zero.second, Register());
      }
    }
    return true;
  }
};

char DeadWalkWords::ID = 0;

} // namespace

llvm::Pass *perryDeadWalkWords() { return new DeadWalkWords(); }
