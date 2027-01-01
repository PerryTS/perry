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
//
// A word of the frame this activation has not written yet shows what an older
// callee of the caller left there. It is emptied as well, once in an
// activation: at the mark, or, for a mark in a loop, in front of the outermost
// loop around it. (A callee-saved register not written yet holds the caller's
// value and is no word of this function.) A local object is emptied only where
// no path has touched it: behind that anyone may know its address. Every
// instruction that touches an object names it: `LocalSlots` sees to that.

#include "llvm/ADT/BitVector.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SCCIterator.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/LivePhysRegs.h"
#include "llvm/CodeGen/LocalStackSlotAllocation.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachinePassManager.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetFrameLowering.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetRegisterInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/CodeGen/WinEHFuncInfo.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/Target/TargetMachine.h"

#include "dead_words.h"

using namespace llvm;

namespace {

constexpr StringLiteral MARK = "perry.walk.end";

bool isMarkText(const MachineInstr &instr) {
  return instr.isInlineAsm() &&
         StringRef(instr.getOperand(InlineAsm::MIOp_AsmString).getSymbolName()).contains(MARK);
}

// LLVM's local stack slot allocation, left out of a function that holds a mark.
// For a target with short displacements (AArch64) it reaches an object through
// a register made from the address of another one. The instructions then no
// longer name the object they touch, and `DeadWalkWords` would take a written
// object for an untouched one and empty it. Without it frame lowering forms
// each address itself.
class LocalSlots : public MachineFunctionPass {
public:
  static char ID;
  LocalSlots() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry local stack slots"; }
  void getAnalysisUsage(AnalysisUsage &usage) const override {
    usage.setPreservesCFG();
    MachineFunctionPass::getAnalysisUsage(usage);
  }

  bool runOnMachineFunction(MachineFunction &MF) override {
    for (const MachineBasicBlock &block : MF)
      if (any_of(block, isMarkText))
        return false;
    MachineFunctionAnalysisManager none;
    return !LocalStackSlotAllocationPass().run(MF, none).areAllPreserved();
  }
};

char LocalSlots::ID = 0;

// The marks behind which the frame is still seen by a collection: a call is
// reached before the next mark. A frame that only returns takes its words
// along (a tail call runs without it).
SmallVector<MachineInstr *> marksOf(MachineFunction &MF) {
  SmallVector<MachineInstr *> marks;
  for (MachineBasicBlock &block : MF)
    for (MachineInstr &instr : block)
      if (isMarkText(instr))
        marks.push_back(&instr);
  if (marks.empty())
    return marks;
  // Whether a call comes before a mark, from the start of each block.
  BitVector calls(MF.getNumBlockIDs());
  auto from = [&](MachineBasicBlock &block, MachineBasicBlock::iterator at) {
    for (; at != block.end(); ++at) {
      if (isMarkText(*at))
        return false;
      if (at->isCall() && !at->isReturn())
        return true;
    }
    return any_of(block.successors(),
                  [&](const auto *next) { return calls.test(next->getNumber()); });
  };
  for (bool changed = true; changed;) {
    changed = false;
    for (MachineBasicBlock &block : reverse(MF))
      if (!calls.test(block.getNumber()) && from(block, block.begin())) {
        calls.set(block.getNumber());
        changed = true;
      }
  }
  erase_if(marks, [&](MachineInstr *mark) {
    return !from(*mark->getParent(), std::next(mark->getIterator()));
  });
  return marks;
}

// The places a block is reached through that run at most once in an activation.
class Once {
  MachineFunction &MF;
  // The outermost loop of each block (0: none).
  std::vector<unsigned> loopOf;

public:
  Once(MachineFunction &MF) : MF(MF), loopOf(MF.getNumBlockIDs()) {
    unsigned loops = 0;
    for (auto at = scc_begin(&MF); !at.isAtEnd(); ++at)
      if (at.hasCycle()) {
        ++loops;
        for (const MachineBasicBlock *block : *at)
          loopOf[block->getNumber()] = loops;
      }
  }
  bool repeats(const MachineBasicBlock &block) const { return loopOf[block.getNumber()]; }
  // `block`, or, if it runs more than once, the blocks in front of the
  // outermost loops around it.
  SmallPtrSet<MachineBasicBlock *, 8> of(MachineBasicBlock &block) const {
    SmallPtrSet<MachineBasicBlock *, 8> found, seen;
    SmallVector<MachineBasicBlock *> todo{&block};
    while (!todo.empty()) {
      MachineBasicBlock *here = todo.pop_back_val();
      if (!seen.insert(here).second)
        continue;
      const unsigned loop = loopOf[here->getNumber()];
      if (!loop) {
        found.insert(here);
        continue;
      }
      for (MachineBasicBlock &inside : MF)
        if (loopOf[inside.getNumber()] == loop)
          for (MachineBasicBlock *from : inside.predecessors())
            if (loopOf[from->getNumber()] != loop)
              todo.push_back(from);
    }
    return found;
  }
};

// A zero in a vector register that is free in front of `here`, and the stores
// that put it into the frame. No flag changes.
class Zero {
  MachineBasicBlock &block;
  MachineBasicBlock::iterator here;
  MachineFunction &MF;
  const TargetRegisterInfo &TRI;
  const TargetInstrInfo &TII;
  // The register classes of a 16-byte and an 8-byte store.
  const TargetRegisterClass *whole = nullptr, *half = nullptr;
  MCRegister wide, low;

public:
  Zero(MachineBasicBlock &block, MachineBasicBlock::iterator here)
      : block(block), here(here), MF(*block.getParent()),
        TRI(*MF.getSubtarget().getRegisterInfo()), TII(*MF.getSubtarget().getInstrInfo()) {
    const MachineRegisterInfo &MRI = MF.getRegInfo();
    for (unsigned id = 0; id < TRI.getNumRegClasses(); ++id) {
      const TargetRegisterClass *rc = TRI.getRegClass(id);
      if (!rc->isAllocatable() || TRI.isGeneralPurposeRegister(MF, *rc->begin()))
        continue;
      auto widest = [&](const TargetRegisterClass *&best, unsigned size, MVT type) {
        if (TRI.getSpillSize(*rc) == size && TRI.isTypeLegalForClass(*rc, type) &&
            (!best || rc->getNumRegs() > best->getNumRegs()))
          best = rc;
      };
      widest(whole, 16, MVT::v2i64);
      widest(half, 8, MVT::f64);
    }
    if (!whole || !half)
      return;
    LivePhysRegs physical(TRI);
    physical.addLiveOuts(block);
    for (auto behind = block.end(); behind != here;)
      if (--behind; !behind->isDebugInstr())
        physical.stepBackward(*behind);
    for (MCPhysReg reg : TRI.getRawAllocationOrder(*whole, MF))
      if (!wide && !MRI.isReserved(reg) && physical.available(MRI, reg) &&
          !TRI.isCalleeSavedPhysReg(reg, MF))
        for (MCPhysReg part : TRI.subregs_inclusive(reg))
          if (!wide && half->contains(part)) {
            wide = reg;
            low = part;
          }
    if (!wide)
      return;
    DebugLoc line = here == block.end() ? DebugLoc() : here->getDebugLoc();
    TII.buildClearRegister(wide, block, here, line, false);
  }
  explicit operator bool() const { return wide.isValid(); }
  // `size` (8 or 16) bytes at `offset` of the object `index`; the store, and
  // the place of the frame index in it.
  std::pair<MachineInstr *, unsigned> store(int index, int64_t offset, unsigned size) {
    TII.storeRegToStackSlot(block, here, size == 8 ? low : wide, false, index,
                            size == 8 ? half : whole, Register());
    MachineInstr &made = *std::prev(here);
    unsigned at = 0;
    while (!made.getOperand(at).isFI())
      ++at;
    if (offset) {
      // Both targets keep the displacement in a fixed place behind the frame
      // index: x86 in bytes, AArch64 in units of the access.
      const bool x86 = MF.getTarget().getTargetTriple().isX86();
      made.getOperand(at + (x86 ? 3 : 1)).setImm(x86 ? offset : offset / int64_t(size));
      made.dropMemRefs(MF);
    }
    return {&made, at};
  }
};

class DeadWalkWords : public MachineFunctionPass {
public:
  static char ID;
  DeadWalkWords() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry dead walk words"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    SmallVector<MachineInstr *> marks = marksOf(MF);
    // Behind the second return of a `setjmp` the graph does not show the paths.
    if (marks.empty() || MF.exposesReturnsTwice())
      return false;
    const auto &TRI = *MF.getSubtarget().getRegisterInfo();
    const auto &TII = *MF.getSubtarget().getInstrInfo();
    const MachineRegisterInfo &MRI = MF.getRegInfo();
    MachineFrameInfo &frame = MF.getFrameInfo();
    if (frame.getUseLocalStackAllocationBlock())
      report_fatal_error("a marked function reaches one stack object through another");

    // The words: whole callee-saved registers this function writes, then the
    // words of the spill slots: two values of different size may share a slot,
    // and the wide one says nothing about the narrow one. Then the local
    // objects. Each of them owns whole words, so no part of a word is left
    // without an owner.
    SmallVector<MCRegister> regs;
    for (const MCPhysReg *reg = MRI.getCalleeSavedRegs(); reg && *reg; ++reg)
      if (!MRI.isReserved(*reg) && MRI.isPhysRegModified(*reg))
        regs.push_back(*reg);
    const unsigned pointer = MF.getDataLayout().getPointerSize();
    SmallVector<std::pair<int, int64_t>> slots;
    DenseMap<int, unsigned> slotAt, objectAt;
    DenseMap<int, int64_t> sizeOf;
    SmallVector<int> objects;
    SmallDenseSet<int, 4> foreign;
    if (frame.hasStackProtectorIndex())
      foreign.insert(frame.getStackProtectorIndex());
    // The unwinder writes a caught value; no instruction names its object.
    if (const WinEHFuncInfo *info = MF.getWinEHFuncInfo())
      for (const auto &entry : info->TryBlockMap)
        for (const auto &handler : entry.HandlerArray)
          foreign.insert(handler.CatchObj.FrameIndex);
    for (int index = 0, end = frame.getObjectIndexEnd(); index < end; ++index) {
      if (frame.isDeadObjectIndex(index) || frame.isVariableSizedObjectIndex(index) ||
          frame.getStackID(index) != TargetStackID::Default || foreign.contains(index))
        continue;
      const int64_t size = frame.getObjectSize(index);
      const Align align = frame.getObjectAlign(index);
      if (size % pointer || align < pointer) {
        frame.setObjectSize(index, alignTo(size, pointer));
        frame.setObjectAlignment(index, std::max(align, Align(pointer)));
      }
      sizeOf[index] = size;
      if (frame.isSpillSlotObjectIndex(index)) {
        slotAt[index] = regs.size() + slots.size();
        for (int64_t at = 0; at < frame.getObjectSize(index); at += pointer)
          slots.push_back({index, at});
      } else {
        objectAt[index] = objects.size();
        objects.push_back(index);
      }
    }
    const unsigned words = regs.size() + slots.size();
    if (!words && objects.empty())
      return false;

    // Whether the address at operand `at` is the start of the slot. A reload
    // folded into its user may add a displacement its memory operand does not
    // tell (`movlps 8(slot)`), and a stack map has operands of its own.
    const bool x86 = MF.getTarget().getTargetTriple().isX86();
    auto namesStart = [&](const MachineInstr &instr, unsigned at) {
      auto is = [&](unsigned behind, int64_t value) {
        return at + behind < instr.getNumOperands() && instr.getOperand(at + behind).isImm() &&
               instr.getOperand(at + behind).getImm() == value;
      };
      if (!isTargetSpecificOpcode(instr.getOpcode()))
        return false;
      if (!x86)
        return is(1, 0);
      // Scale, index, displacement.
      const MachineOperand *index = is(3, 0) ? &instr.getOperand(at + 2) : nullptr;
      return is(1, 1) && index && index->isReg() && !index->getReg();
    };

    // What an instruction does to the words of a slot it names: anything but a
    // store of the whole word counts as a read. An access that does not say
    // which bytes it touches touches them all.
    auto slotsOf = [&](const MachineInstr &instr, auto &&access) {
      int stored = 0;
      Register value = TII.isStoreToStackSlot(instr, stored);
      for (unsigned at = 0; at < instr.getNumOperands(); ++at)
        if (const MachineOperand &operand = instr.getOperand(at); operand.isFI())
          if (auto first = slotAt.find(operand.getIndex()); first != slotAt.end()) {
            const int64_t slot = sizeOf[operand.getIndex()];
            int64_t to = slot;
            bool known = false;
            if (namesStart(instr, at) && instr.hasOneMemOperand()) {
              const MachineMemOperand &memory = **instr.memoperands_begin();
              const auto *place =
                  dyn_cast_or_null<FixedStackPseudoSourceValue>(memory.getPseudoValue());
              const auto size = memory.getSize();
              if (place && place->getFrameIndex() == operand.getIndex() && !memory.getOffset() &&
                  size.hasValue() && !size.isScalable()) {
                known = true;
                to = int64_t(size.getValue().getFixedValue());
              }
            }
            const bool stores = known && value && stored == operand.getIndex();
            for (int64_t word = 0; word < slot; word += pointer) {
              const int64_t end = std::min(word + int64_t(pointer), slot);
              if (word < to)
                access(first->second + word / pointer, stores && end <= to, instr.mayStore());
            }
          }
    };

    // Backward: which words are read later. A call may leave for each landing
    // pad of its block, whatever the block does behind it.
    std::vector<BitVector> liveIn(MF.getNumBlockIDs(), BitVector(words));
    auto padsOf = [&](const MachineBasicBlock &block, BitVector &live) {
      for (const MachineBasicBlock *next : block.successors())
        if (next->isEHPad())
          live |= liveIn[next->getNumber()];
    };
    // `Backward` below sums up this rule for a whole block: a change here is a
    // change there, or the words live at a mark and at the block's start disagree.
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
    // A round over the blocks asks no instruction: what a block does to the
    // words is taken from its instructions once. Of the pads' words its first
    // call adds the ones that no store in front of it empties (`padKept`).
    struct Backward {
      BitVector read, kept, padKept;
    };
    std::vector<Backward> backward(MF.getNumBlockIDs());
    for (const MachineBasicBlock &block : MF) {
      const BitVector none(words);
      Backward &sum = backward[block.getNumber()] = {none, BitVector(words, true), none};
      for (const MachineInstr &instr : reverse(block)) {
        if (instr.isDebugInstr())
          continue;
        slotsOf(instr, [&](unsigned word, bool whole, bool) {
          if (whole) {
            sum.read.reset(word);
            sum.kept.reset(word);
            sum.padKept.reset(word);
          } else {
            sum.read.set(word);
          }
        });
        if (instr.isCall())
          sum.padKept.set();
      }
    }
    for (bool changed = true; changed;) {
      changed = false;
      for (MachineBasicBlock &block : reverse(MF)) {
        const Backward &sum = backward[block.getNumber()];
        BitVector live = liveOut(block), pads(words);
        padsOf(block, pads);
        live &= sum.kept;
        pads &= sum.padKept;
        live |= pads;
        live |= sum.read;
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
    // The instructions of a block up to a mark (none: up to its end), taken
    // together: the words they may write, the slots they fill whole, the
    // objects they name.
    struct Stretch {
      BitVector written, whole, named;
      const MachineInstr *mark = nullptr;
    };
    std::vector<SmallVector<Stretch, 1>> stretches(MF.getNumBlockIDs());
    for (const MachineBasicBlock &block : MF) {
      auto &list = stretches[block.getNumber()];
      const Stretch none{BitVector(words), BitVector(words), BitVector(objects.size())};
      list.push_back(none);
      for (const MachineInstr &instr : block) {
        if (isMark.contains(&instr)) {
          list.back().mark = &instr;
          list.push_back(none);
          continue;
        }
        if (instr.isDebugInstr())
          continue;
        Stretch &here = list.back();
        if (!instr.isCall())
          for (unsigned at = 0; at < regs.size(); ++at)
            if (!here.written.test(at) && instr.modifiesRegister(regs[at], &TRI))
              here.written.set(at);
        slotsOf(instr, [&](unsigned word, bool whole, bool stores) {
          if (stores)
            here.written.set(word);
          if (whole)
            here.whole.set(word);
        });
        for (const MachineOperand &operand : instr.operands())
          if (operand.isFI())
            if (auto at = objectAt.find(operand.getIndex()); at != objectAt.end())
              here.named.set(at->second);
      }
    }
    std::vector<BitVector> dirtyOut(MF.getNumBlockIDs(), BitVector(words));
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
            for (const Stretch &part : stretches[from->getNumber()])
              dirty |= part.written;
        for (const Stretch &part : stretches[block.getNumber()]) {
          dirty |= part.written;
          if (!part.mark)
            continue;
          dirtyAt[part.mark] = dirty;
          dirty.reset(dead[part.mark]);
        }
        if (dirty != dirtyOut[block.getNumber()]) {
          dirtyOut[block.getNumber()] = dirty;
          changed = true;
        }
      }
    }

    // Words this activation has not written yet. `fresh`: slots some path
    // brings here unwritten. `touched`: objects some path has named. `stale`:
    // objects some path brings here not emptied yet.
    const Once once(MF);
    const unsigned blocks = MF.getNumBlockIDs();
    DenseMap<const MachineInstr *, BitVector> freshAt, emptyAt;
    std::vector<BitVector> freshOut(blocks, BitVector(words)),
        touchedOut(blocks, BitVector(objects.size())), staleOut(touchedOut);
    BitVector unwritten(words);
    unwritten.set(regs.size(), words);
    auto freshIn = [&](const MachineBasicBlock &block) {
      BitVector fresh(words);
      if (&block == &MF.front())
        fresh = unwritten;
      for (const MachineBasicBlock *from : block.predecessors())
        fresh |= freshOut[from->getNumber()];
      return fresh;
    };
    auto touchedIn = [&](const MachineBasicBlock &block) {
      BitVector touched(objects.size());
      for (const MachineBasicBlock *from : block.predecessors())
        touched |= touchedOut[from->getNumber()];
      return touched;
    };
    for (bool changed = true; changed;) {
      changed = false;
      for (MachineBasicBlock &block : MF) {
        BitVector fresh = freshIn(block), touched = touchedIn(block);
        BitVector stale(objects.size(), &block == &MF.front());
        for (const MachineBasicBlock *from : block.predecessors())
          stale |= staleOut[from->getNumber()];
        // A landing pad is entered from inside its predecessors.
        if (block.isEHPad())
          for (const MachineBasicBlock *from : block.predecessors())
            fresh |= freshIn(*from);
        for (const Stretch &part : stretches[block.getNumber()]) {
          fresh.reset(part.whole);
          touched |= part.named;
          if (!part.mark)
            continue;
          freshAt[part.mark] = fresh;
          fresh.reset(dead[part.mark]);
          BitVector &empty = emptyAt[part.mark] = stale;
          empty.reset(touched);
          if (!once.repeats(block))
            stale.reset(empty);
        }
        if (fresh != freshOut[block.getNumber()] || touched != touchedOut[block.getNumber()] ||
            stale != staleOut[block.getNumber()]) {
          freshOut[block.getNumber()] = fresh;
          touchedOut[block.getNumber()] = touched;
          staleOut[block.getNumber()] = stale;
          changed = true;
        }
      }
    }

    // The blocks from which a mark can still be reached.
    BitVector ahead(blocks);
    SmallVector<const MachineBasicBlock *> work;
    for (const MachineInstr *mark : marks)
      work.push_back(mark->getParent());
    while (!work.empty()) {
      const MachineBasicBlock *block = work.pop_back_val();
      if (ahead.test(block->getNumber()))
        continue;
      ahead.set(block->getNumber());
      work.append(block->pred_begin(), block->pred_end());
    }

    // What to empty at a mark or at the end of a block.
    struct Place {
      BitVector words, objects;
    };
    std::vector<Place> atMark(marks.size(), {BitVector(words), BitVector(objects.size())});
    std::vector<Place> atEnd(blocks, {BitVector(words), BitVector(objects.size())});
    auto emptyObjects = [&](MachineBasicBlock &block, const BitVector &which) {
      if (which.any())
        for (MachineBasicBlock *end : once.of(block))
          atEnd[end->getNumber()].objects |= which;
    };
    for (auto [mark, place] : zip(marks, atMark)) {
      MachineBasicBlock *block = mark->getParent();
      place.words = dirtyAt[mark];
      BitVector fresh = freshAt[mark];
      if (!once.repeats(*block)) {
        place.words |= fresh;
        place.objects = emptyAt[mark];
      } else {
        fresh &= dead[mark];
        for (MachineBasicBlock *end : once.of(*block)) {
          BitVector live = liveOut(*end), none(words), clear = fresh;
          for (auto last = end->rbegin(); last != end->rend() && last->isTerminator(); ++last)
            stepBack(*last, none, live);
          clear &= freshOut[end->getNumber()];
          clear.reset(live);
          atEnd[end->getNumber()].words |= clear;
        }
        emptyObjects(*block, emptyAt[mark]);
      }
      place.words &= dead[mark];
    }
    // An object some paths touch and others do not is emptied where the last
    // untouched path ends.
    for (MachineBasicBlock &block : MF) {
      if (!ahead.test(block.getNumber()))
        continue;
      const BitVector in = touchedIn(block);
      for (MachineBasicBlock *from : block.predecessors()) {
        BitVector lost = staleOut[from->getNumber()];
        lost &= in;
        lost.reset(touchedOut[from->getNumber()]);
        emptyObjects(*from, lost);
      }
    }

    auto write = [&](MachineBasicBlock &block, MachineBasicBlock::iterator here,
                     const Place &place) {
      for (unsigned word : place.words.set_bits()) {
        if (word >= regs.size())
          break;
        // AArch64 preserves the low half of a vector register and clears the
        // whole one; no part of it is live here (`available`).
        MCRegister reg = regs[word];
        if (!TRI.isGeneralPurposeRegister(MF, reg))
          for (MCPhysReg wide : TRI.superregs(reg))
            if (TRI.isTypeLegalForClass(*TRI.getMinimalPhysRegClass(wide), MVT::v2i64))
              reg = wide;
        DebugLoc line = here == block.end() ? DebugLoc() : here->getDebugLoc();
        TII.buildClearRegister(reg, block, here, line);
      }
      SmallVector<std::tuple<int, int64_t, int64_t>> fill;
      for (unsigned word : place.words.set_bits())
        if (word >= regs.size()) {
          auto [index, at] = slots[word - regs.size()];
          if (!fill.empty() && std::get<0>(fill.back()) == index && std::get<2>(fill.back()) == at)
            std::get<2>(fill.back()) += pointer;
          else
            fill.push_back({index, at, at + pointer});
        }
      for (unsigned object : place.objects.set_bits())
        fill.push_back({objects[object], 0, frame.getObjectSize(objects[object])});
      if (fill.empty())
        return;
      Zero zero(block, here);
      if (!zero)
        return;
      for (auto [index, from, to] : fill) {
        const bool wide = frame.getObjectAlign(index) >= 16;
        for (int64_t offset = from; offset < to;) {
          const unsigned step = wide && offset % 16 == 0 && to - offset >= 16 ? 16 : 8;
          zero.store(index, offset, step);
          offset += step;
        }
      }
    };
    for (auto [mark, place] : zip(marks, atMark))
      write(*mark->getParent(), std::next(mark->getIterator()), place);
    for (MachineBasicBlock &block : MF) {
      Place &place = atEnd[block.getNumber()];
      // In front of the call a landing pad is entered from. An object nothing
      // has touched at the end of the block is untouched there as well.
      if (place.objects.any() && any_of(block.successors(), [](auto *next) { return next->isEHPad(); })) {
        write(block, block.SkipPHIsLabelsAndDebug(block.begin()),
              {BitVector(words), place.objects});
        place.objects.reset();
      }
      if (place.words.any() || place.objects.any())
        write(block, block.getFirstTerminator(), place);
    }
    return true;
  }
};

char DeadWalkWords::ID = 0;

// The words of a marked function's frame that belong to nothing: alignment
// leaves them between the objects and at the bottom. Known once the frame is
// laid out, so this pass runs right behind frame lowering. No instruction of
// the function names them; they are emptied once in an activation. The room
// for outgoing arguments at the bottom is written by every call that uses it
// and is dead between two calls: emptied at every mark.
class DeadFrameGaps : public MachineFunctionPass {
public:
  static char ID;
  DeadFrameGaps() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry dead frame gaps"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    SmallVector<MachineInstr *> marks = marksOf(MF);
    if (marks.empty() || MF.exposesReturnsTwice())
      return false;
    const auto &TRI = *MF.getSubtarget().getRegisterInfo();
    const auto &TFI = *MF.getSubtarget().getFrameLowering();
    const MachineFrameInfo &frame = MF.getFrameInfo();
    const int64_t bottom = TFI.getOffsetOfLocalArea() - int64_t(frame.getStackSize());

    // The part of the frame below the saved registers.
    int64_t top = TFI.getOffsetOfLocalArea();
    SmallVector<std::pair<int64_t, int64_t>> owned;
    int anchor = -1;
    for (int index = frame.getObjectIndexBegin(); index < frame.getObjectIndexEnd(); ++index) {
      if (frame.isDeadObjectIndex(index) || frame.isVariableSizedObjectIndex(index) ||
          frame.getStackID(index) != TargetStackID::Default)
        continue;
      const int64_t from = frame.getObjectOffset(index);
      if (index < 0) {
        if (from < 0)
          top = std::min(top, from);
        continue;
      }
      owned.emplace_back(from, from + frame.getObjectSize(index));
      if (anchor < 0 && frame.getObjectSize(index) >= 8)
        anchor = index;
    }
    for (const CalleeSavedInfo &saved : frame.getCalleeSavedInfo())
      if (!saved.isSpilledToReg())
        top = std::min(top, frame.getObjectOffset(saved.getFrameIdx()));
    if (anchor < 0)
      return false;
    const int64_t calls = TFI.hasReservedCallFrame(MF) ? int64_t(frame.getMaxCallFrameSize()) : 0;
    SmallVector<int64_t> gaps, outgoing;
    for (int64_t at = alignTo(bottom, Align(8)); at + 8 <= top; at += 8)
      if (none_of(owned, [&](auto &range) { return at < range.second && range.first < at + 8; }))
        (at < bottom + calls ? outgoing : gaps).push_back(at);
    if (gaps.empty() && outgoing.empty())
      return false;

    // Where the frame stands: behind its set-up, which shrink wrapping may have
    // moved into a part of the function, and in front of its removal.
    const unsigned blocks = MF.getNumBlockIDs();
    BitVector sets(blocks), removes(blocks), standsOut(blocks, true);
    for (const MachineBasicBlock &block : MF)
      for (const MachineInstr &instr : block) {
        if (instr.getFlag(MachineInstr::FrameSetup))
          sets.set(block.getNumber());
        if (instr.getFlag(MachineInstr::FrameDestroy))
          removes.set(block.getNumber());
      }
    auto standsIn = [&](const MachineBasicBlock &block) {
      return sets.test(block.getNumber()) ||
             (!block.pred_empty() && all_of(block.predecessors(), [&](const auto *from) {
               return standsOut.test(from->getNumber());
             }));
    };
    for (bool changed = true; changed;) {
      changed = false;
      for (const MachineBasicBlock &block : MF)
        if (standsOut.test(block.getNumber()) &&
            (removes.test(block.getNumber()) || !standsIn(block))) {
          standsOut.reset(block.getNumber());
          changed = true;
        }
    }

    bool written = false;
    auto empty = [&](MachineBasicBlock &block, MachineBasicBlock::iterator here,
                     ArrayRef<int64_t> words) {
      if (words.empty())
        return;
      Zero zero(block, here);
      if (!zero)
        return;
      for (int64_t word : words) {
        auto [made, at] = zero.store(anchor, word - frame.getObjectOffset(anchor), 8);
        // The frame is laid out: what is left of the store's frame index. Every
        // register is assigned by now, so on AArch64 a word the store does not
        // reach from the base register stays as it is:
        // `eliminateFrameIndex` would name a new register for its address.
        if (MF.getTarget().getTargetTriple().isX86()) {
          TRI.eliminateFrameIndex(made, 0, at);
          continue;
        }
        Register base;
        const int64_t offset = TFI.getFrameIndexReference(MF, anchor, base).getFixed();
        if (TRI.isFrameOffsetLegal(made, base, offset))
          TRI.resolveFrameIndex(*made, base, offset);
        else
          made->eraseFromParent();
      }
      written = true;
    };
    const Once once(MF);
    SmallPtrSet<MachineBasicBlock *, 8> done;
    for (MachineInstr *mark : marks) {
      MachineBasicBlock &block = *mark->getParent();
      const auto behind = std::next(mark->getIterator());
      if (!standsIn(block))
        continue;
      empty(block, behind, outgoing);
      auto places = once.of(block);
      if (!once.repeats(block) ||
          any_of(places, [&](auto *end) { return !standsOut.test(end->getNumber()); }))
        empty(block, behind, gaps);
      else
        for (MachineBasicBlock &end : MF)
          if (places.contains(&end) && done.insert(&end).second)
            empty(end, end.getFirstTerminator(), gaps);
    }
    return written;
  }
};

char DeadFrameGaps::ID = 0;

} // namespace

llvm::Pass *perryLocalSlots() { return new LocalSlots(); }
llvm::Pass *perryDeadWalkWords() { return new DeadWalkWords(); }
llvm::Pass *perryDeadFrameGaps() { return new DeadFrameGaps(); }
