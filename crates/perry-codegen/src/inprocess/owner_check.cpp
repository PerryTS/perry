// The checker of rule R-OWNER-WORD (measurement and tests, off by default).
//
// The collector finds an object only by a word that names it: the boxed value,
// or an address inside its cell (`pheap/scan.rs`, `named_as`). An address
// computed from such a word may lie outside the cell. While a call that can
// collect runs, some word of the frame has to name the object of every such
// address the frame still needs: its owner.
//
// This pass reads the machine code where it is final but for registers: behind
// every pass that computes or moves an address, in front of the ones that
// remove the phis. From here on values are only copied, spilled and reloaded.
// It knows nothing of the pass that keeps the owners (`owner_words.rs`).
//
// Every 64-bit register is one of
//   number   no address: a constant, a float result, a product, a stack address;
//   root     a word taken as it is from memory, a call or a parameter;
//   derived  computed from roots by anything else, known or not.
// A derived word names its object only when it is the root plus a constant for
// which that is certain at every cell size. Everything else is in doubt, and
// for a doubtful word that is live over a call that can collect, a word that
// names the object of each of its roots has to be live over it as well.
//
// `PERRY_OWNER_CHECK=<file>`: one line for every such pair without an owner
// (`bare`), for a doubtful word handed to a call (`argument`) without one, for
// a doubtful word written to memory (`stored`) or returned (`returned`), and
// one line of sums (`sum`) for every function.

#include <set>

#include "llvm/ADT/BitVector.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/MapVector.h"
#include "llvm/ADT/PostOrderIterator.h"
#include "llvm/ADT/SmallSet.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/CodeGen/MachineConstantPool.h"
#include "llvm/CodeGen/MachineDominators.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetRegisterInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/IR/Module.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/TargetParser/Triple.h"

#include "dead_words.h"

using namespace llvm;

namespace {

constexpr uint64_t LOW48 = (uint64_t(1) << 48) - 1;
// Offsets from the start of a cell that lie in it (or name its header or its
// end) whatever its size.
constexpr int64_t IN_LOW = -8, IN_HIGH = 8;
// `perry_abi::RECEIVER_HANDLE_FLOOR`.
constexpr int64_t BIAS = 0x200000;
constexpr uint64_t TAGS[] = {0x7FFD, 0x7FFF, 0x7FFA};

// A root: a register, or (`join`) what the phi `reg` has of the register `at`.
struct Root {
  unsigned reg = 0;
  unsigned at = 0;
  bool join = false;
  bool operator==(const Root &o) const { return reg == o.reg && at == o.at && join == o.join; }
};

struct Word {
  enum Kind { Unset, Number, Derived } kind = Unset;
  SmallVector<Root, 2> roots;
  // `root + offset`, the root's upper 16 bits cleared first when `masked`.
  bool exact = false, masked = false;
  int64_t offset = 0;
  // Several whole words side by side in a vector.
  bool lanes = false;
  // A number the allocator keeps: the sum of two is the address of a new cell.
  bool arena = false;

  bool operator==(const Word &o) const {
    return kind == o.kind && arena == o.arena && roots == o.roots && exact == o.exact && masked == o.masked &&
           offset == o.offset && lanes == o.lanes && raw == o.raw;
  }
  // The root is an address without a tag.
  bool raw = false;
  bool names() const {
    if (kind != Derived || !exact)
      return false;
    auto good = [](int64_t o) { return (o >= IN_LOW && o <= IN_HIGH) || o == -BIAS; };
    // A tag put on by an addition makes the box of it.
    if (masked || raw)
      return good(offset) || any_of(TAGS, [&](uint64_t tag) { return uint64_t(offset) == tag << 48; });
    if (offset == 0)
      return true;
    for (uint64_t tag : TAGS) {
      if (good(int64_t(uint64_t(offset) + (tag << 48))))
        return true;
      // The box of a new cell, made from its first address or its header's.
      const uint64_t plain = uint64_t(offset) - (tag << 48);
      if (plain == 0 || plain == 8)
        return true;
    }
    return false;
  }
  bool doubtful() const { return kind == Derived && !names(); }
};

Word number() {
  Word w;
  w.kind = Word::Number;
  return w;
}

// The runtime's table of operands (`nanbox_operands.rs`): a read is a constant.
ArrayRef<uint64_t> operandTable;

class OwnerCheck : public MachineFunctionPass {
  const MachineRegisterInfo *MRI;
  const TargetInstrInfo *TII;
  const TargetRegisterInfo *TRI;
  bool arm;
  std::vector<Word> words;
  // Registers a load or store uses as its address as they are. A boxed value
  // is no address the machine accepts, so none of these is one.
  BitVector addresses;
  StringMap<unsigned> odd;

public:
  static char ID;
  OwnerCheck() : MachineFunctionPass(ID) {}
  StringRef getPassName() const override { return "Perry owner word check"; }

  Word root(Register reg) const {
    Word w;
    w.kind = Word::Derived;
    w.exact = true;
    w.raw = addresses.test(reg.virtRegIndex());
    w.roots.push_back({reg.virtRegIndex(), 0, false});
    return w;
  }
  bool wide(Register reg) const {
    return reg.isVirtual() && TRI->getRegSizeInBits(*MRI->getRegClass(reg)) >= 64;
  }
  // The word a register operand reads; a part below 64 bits is a number.
  Word read(const MachineOperand &op) const {
    if (!op.isReg() || !op.getReg().isVirtual() || !wide(op.getReg()))
      return number();
    if (op.getSubReg() && TRI->getSubRegIdxSize(op.getSubReg()) < 64)
      return number();
    return words[op.getReg().virtRegIndex()];
  }
  static std::optional<int64_t> fromTable(const MachineInstr &mi) {
    for (const MachineOperand &op : mi.operands())
      if (op.isGlobal() && op.getGlobal()->getName() == "PERRY_NANBOX_OPERANDS" &&
          uint64_t(op.getOffset()) / 8 < operandTable.size())
        return int64_t(operandTable[op.getOffset() / 8]);
    return std::nullopt;
  }
  std::optional<int64_t> constant(const MachineOperand &op, unsigned depth = 0) const {
    if (op.isImm())
      return op.getImm();
    if (!op.isReg() || !op.getReg().isVirtual() || depth > 4)
      return std::nullopt;
    const MachineInstr *def = MRI->getVRegDef(op.getReg());
    if (!def)
      return std::nullopt;
    StringRef name = TII->getName(def->getOpcode());
    if ((name.starts_with("MOV64ri") || name.starts_with("MOV32ri") || name == "MOVi64imm" ||
         name == "MOVi32imm") &&
        def->getOperand(1).isImm()) {
      int64_t v = def->getOperand(1).getImm();
      return name.contains("32ri") || name == "MOVi32imm" ? int64_t(uint32_t(v)) : v;
    }
    if (name == "MOV64rm")
      return fromTable(*def);
    if (name == "MOV8ri" && def->getOperand(1).isImm())
      return def->getOperand(1).getImm() & 255;
    if (def->isInsertSubreg())
      return constant(def->getOperand(2), depth + 1);
    if (def->isSubregToReg())
      return constant(def->getOperand(def->getNumOperands() - 2), depth + 1);
    if (def->isCopy() && !def->getOperand(1).getSubReg())
      return constant(def->getOperand(1), depth + 1);
    return std::nullopt;
  }

  static void unite(Word &to, const Word &from) {
    for (const Root &r : from.roots)
      if (!is_contained(to.roots, r))
        to.roots.push_back(r);
  }
  // Computed from `parts` in a way this pass does not follow.
  static Word mix(ArrayRef<Word> parts) {
    Word w;
    for (const Word &p : parts) {
      if (p.kind == Word::Unset)
        return Word();
      if (p.kind == Word::Derived) {
        w.kind = Word::Derived;
        unite(w, p);
      }
    }
    if (w.kind == Word::Unset)
      w.kind = Word::Number;
    // No order: the same set from the same operands.
    sort(w.roots, [](const Root &a, const Root &b) {
      return std::tie(a.join, a.reg, a.at) < std::tie(b.join, b.reg, b.at);
    });
    return w;
  }
  static Word plus(Word w, int64_t by) {
    if (w.kind == Word::Derived && w.exact)
      w.offset = int64_t(uint64_t(w.offset) + uint64_t(by));
    return w;
  }
  static Word low48(Word w) {
    if (w.kind != Word::Derived)
      return w;
    // Clearing the tag of the plain box, or bits that are clear already.
    if (w.exact && !w.lanes && (w.masked || w.raw || w.offset == 0)) {
      w.masked = true;
      return w;
    }
    w.exact = false;
    return w;
  }
  static bool isTag(uint64_t c) {
    return any_of(TAGS, [&](uint64_t tag) { return c == tag << 48; });
  }
  // `w | c`, `w ^ c`: the tag put on an address.
  Word tagged(Word w, uint64_t c, Register reg) const {
    if (w.kind != Word::Derived)
      return w;
    // At 8 behind a header (a new cell) or on the plain start.
    if (w.exact && !w.lanes && isTag(c) &&
        (w.offset == 8 || (w.masked ? w.offset == 0 : w.names()))) {
      w.masked = w.raw = false;
      w.offset = 0;
      return w;
    }
    // Only the start of a cell is put into a box: the box is an owner.
    if (isTag(c))
      return root(reg);
    // A box of another kind: the scan takes none for a reference.
    if (w.names() && c && !(c & LOW48) && (w.masked || w.raw || w.offset == 0))
      return number();
    w.exact = w.masked = false;
    w.offset = 0;
    return w;
  }
  static Word masks(const Word &w, uint64_t mask) {
    if (mask < 1 << 16)
      return number(); // no heap address is below 64 KiB
    // The tag off, or as much of it as one kind of box has.
    if ((mask & LOW48) == LOW48 &&
        any_of(TAGS, [&](uint64_t tag) { return (tag & (mask >> 48)) == 0; }))
      return low48(w);
    // Only the tag, or the page of an address: no word that is used as one.
    return (mask & LOW48) == 0 ? number() : mix({w});
  }
  Word add(const Word &a, const Word &b, const MachineOperand &bo, bool minus, Register reg) const {
    if (a.arena && b.arena && !minus)
      return root(reg);
    if (auto c = constant(bo)) {
      if (!minus && a.doubtful() && (isTag(*c) || isTag(uint64_t(*c) - 8)))
        return root(reg);
      return plus(a, minus ? -*c : *c);
    }
    if (a.kind == Word::Derived && b.kind == Word::Unset)
      return Word();
    return mix({a, b});
  }

  // Where a load of a whole word reads: a register and a place in bytes.
  std::optional<std::pair<Register, int64_t>> field(const MachineInstr *mi, unsigned at) const {
    if (!mi || !mi->mayLoad() || mi->getNumOperands() < at + (arm ? 2 : 5))
      return std::nullopt;
    const MachineOperand &base = mi->getOperand(at), &place = mi->getOperand(at + (arm ? 1 : 3));
    if (!base.isReg() || !base.getReg().isVirtual() || !place.isImm() ||
        (!arm && mi->getOperand(at + 2).getReg()))
      return std::nullopt;
    Register from = base.getReg();
    for (const MachineInstr *def = MRI->getVRegDef(from);
         def && def->isCopy() && def->getOperand(1).getReg().isVirtual();
         def = MRI->getVRegDef(from))
      from = def->getOperand(1).getReg();
    return std::pair(from, place.getImm() * (arm ? 8 : 1));
  }
  std::optional<std::pair<Register, int64_t>> field(const MachineOperand &op) const {
    if (!op.isReg() || !op.getReg().isVirtual())
      return std::nullopt;
    const MachineInstr *mi = MRI->getVRegDef(op.getReg());
    while (mi && mi->isCopy() && mi->getOperand(1).getReg().isVirtual())
      mi = MRI->getVRegDef(mi->getOperand(1).getReg());
    if (!mi || TII->getName(mi->getOpcode()) != (arm ? "LDRXui" : "MOV64rm"))
      return std::nullopt;
    return field(mi, 1);
  }
  // The state of a size class starts with the start of its room and the place
  // in it: their sum is a new cell, however the code came by the state.
  static bool birth(std::optional<std::pair<Register, int64_t>> a,
                    std::optional<std::pair<Register, int64_t>> b) {
    return a && b && a->first == b->first && std::abs(a->second - b->second) == 8 &&
           std::min(a->second, b->second) % 64 == 0;
  }

  // AArch64's encoding of a 64-bit mask.
  static std::optional<uint64_t> armMask(int64_t code) {
    unsigned n = (code >> 12) & 1, r = (code >> 6) & 63, s = code & 63;
    if (!n || s == 63)
      return std::nullopt;
    uint64_t ones = (uint64_t(1) << (s + 1)) - 1;
    return r ? (ones >> r) | (ones << (64 - r)) : ones;
  }
  static bool floats(StringRef n) {
    static const char *const X86[] = {"ADDSD", "SUBSD", "MULSD", "DIVSD", "MINSD", "MAXSD",
                                      "MINCSD", "MAXCSD", "SQRTSD", "ROUNDSD", "RNDSCALESD", "CVT", "PADDB", "PADDW", "PADDD", "PSUBB", "PSUBW", "PSUBD",
                                      "FMADD", "FNMADD", "FMSUB", "FNMSUB", "ADDPD", "SUBPD",
                                      "MULPD", "DIVPD", "MINPD", "MAXPD", "MINCPD", "MAXCPD",
                                      "SQRTPD", "ROUNDPD", "HADDPD", "ADDPS", "SUBPS", "MULPS",
                                      "DIVPS", "SQRTPS", "CMPSD", "CMPPD", "PCMP", "ADDSUBPD"};
    StringRef x = n;
    x.consume_front("V");
    for (const char *p : X86)
      if (x.starts_with(p))
        return true;
    static const char *const ARM[] = {"FADD", "FSUB", "FMUL", "FNMUL", "FDIV", "FSQRT", "FRINT",
                                      "SCVTF", "UCVTF", "FCVT", "FMADD", "FMSUB", "FNMADD",
                                      "FNMSUB", "FMAX", "FMIN", "FABS", "FNEG", "FMLA", "FMLS",
                                      "FCM", "CM", "FJCVT"};
    for (const char *p : ARM)
      if (n.starts_with(p))
        return true;
    return false;
  }
  static bool counts(StringRef n) {
    static const char *const NAMES[] = {"ADC", "SBB", "IMUL", "MUL", "SMULL", "UMULL", "SMADDL", "UMADDL", "DIV",
                                        "IDIV", "SDIV", "UDIV", "POPCNT", "LZCNT", "TZCNT", "CLZ",
                                        "RBIT", "SETB", "MOVSX", "MOVZX", "MOVMSK", "PEXT", "CSINC",
                                        "BSR", "BSF", "SBFM", "PMOVMSK"};
    for (const char *p : NAMES)
      if (n.starts_with(p))
        return true;
    return false;
  }
  // Moves whole 64-bit lanes.
  static bool weaves(StringRef n) {
    n.consume_front("V");
    static const char *const NAMES[] = {
        "UNPCKLPD", "UNPCKHPD", "PUNPCKLQDQ", "PUNPCKHQDQ", "MOVLHPS", "MOVHLPS", "SHUFPD",
        "BLENDPD",  "BLENDV", "PBLENDVB", "MOVDDUP",  "PSHUFD",     "PERMQ",      "PERMPD",  "PERM2F128", "BROADCASTSD",
        "INSERTF128", "EXTRACTF128", "INSERTI128", "EXTRACTI128", "PBROADCASTQ", "PINSRQ", "PEXTRQ",
        "MOVHPD", "MOVLPD", "MOVSD", "PERMILPD", "PSLLDQri", "PSRLDQri", "BLENDPS", "PBLENDW", "PERM2I128", "PBLENDD",
        "DUPv2i64", "DUPi64", "ZIP1v2i64", "ZIP2v2i64", "INSvi64", "UMOVvi64", "EXTv16i8"};
    for (const char *p : NAMES)
      if (n.starts_with(p))
        return true;
    return false;
  }

  // The address of a variable, read from the table of the loader.
  static bool ofLoader(const MachineInstr &mi) {
    for (const MachineMemOperand *memory : mi.memoperands())
      if (const PseudoSourceValue *at = memory->getPseudoValue())
        if (at->isGOT() || at->isConstantPool())
          return true;
    return false;
  }
  static bool ofAllocator(const MachineInstr &mi) {
    for (const MachineMemOperand *memory : mi.memoperands())
      if (const Value *at = memory->getValue())
        if (getUnderlyingObject(at)->getName() == "PERRY_PHEAP_STATES")
          return true;
    return false;
  }

  // The first of the five operands x86 addresses memory with.
  static std::optional<unsigned> memoryAt(const MachineInstr &mi) {
    const unsigned n = mi.getNumExplicitOperands();
    for (unsigned i = mi.getNumExplicitDefs(); i + 5 <= n; ++i)
      if (mi.getOperand(i + 1).isImm() && mi.getOperand(i + 2).isReg() &&
          mi.getOperand(i + 4).isReg())
        return i;
    return std::nullopt;
  }

  // The constant in every 64-bit lane of an operand of `mi` that comes from
  // the constant pool, at once or through a register.
  std::optional<uint64_t> poolLanes(const MachineInstr &mi, bool through = true) const {
    for (const MachineOperand &op : mi.uses()) {
      if (op.isCPI()) {
        const auto &entry = mi.getMF()->getConstantPool()->getConstants()[op.getIndex()];
        if (entry.isMachineConstantPoolEntry())
          return std::nullopt;
        const Constant *c = entry.Val.ConstVal;
        if (c->getType()->isVectorTy())
          c = c->getSplatValue(true);
        if (const auto *n = dyn_cast_or_null<ConstantInt>(c); n && n->getBitWidth() == 64)
          return n->getZExtValue();
        if (const auto *n = dyn_cast_or_null<ConstantFP>(c); n && n->getType()->isDoubleTy())
          return n->getValueAPF().bitcastToAPInt().getZExtValue();
      } else if (through && op.isReg() && op.getReg().isVirtual()) {
        const MachineInstr *def = MRI->getVRegDef(op.getReg());
        if (def && def->mayLoad())
          if (auto c = poolLanes(*def, false))
            return c;
      }
    }
    return std::nullopt;
  }
  // `mi` is `x & ~(x >> 63)`: `x`, or 0 when it is negative.
  const MachineOperand *orZero(const MachineInstr &mi) const {
    const MachineInstr *sign = mi.getOperand(1).isReg() && mi.getOperand(1).getReg().isVirtual()
                                   ? MRI->getVRegDef(mi.getOperand(1).getReg())
                                   : nullptr;
    const MachineOperand &x = mi.getOperand(2);
    if (sign && StringRef(TII->getName(sign->getOpcode())).starts_with("SAR64ri") &&
        sign->getOperand(2).getImm() == 63 && x.isReg() &&
        sign->getOperand(1).getReg() == x.getReg())
      return &x;
    return nullptr;
  }

  Word compute(const MachineInstr &mi, unsigned defAt) {
    const MachineOperand &out = mi.getOperand(defAt);
    Register reg = out.getReg();
    if (!wide(reg))
      return number();
    StringRef name = TII->getName(mi.getOpcode());
    if (mi.isPHI())
      return phi(mi);
    if (mi.isImplicitDef())
      return number();
    if (mi.isCopy()) {
      const MachineOperand &from = mi.getOperand(1);
      if (from.getReg().isPhysical())
        return MRI->isReserved(from.getReg()) ? number() : root(reg);
      return read(from);
    }
    if (mi.isSubregToReg() || mi.isInsertSubreg() || mi.isRegSequence()) {
      SmallVector<Word> parts;
      for (const MachineOperand &op : mi.uses())
        if (op.isReg())
          parts.push_back(read(op));
      return lanes(parts);
    }
    if (mi.isCall())
      return root(reg);
    if (mi.isInlineAsm()) {
      // It may hand on what it reads.
      SmallVector<Word> parts;
      bool named = true;
      for (const MachineOperand &op : mi.operands())
        if (op.isReg() && op.isUse() && !op.isImplicit()) {
          parts.push_back(read(op));
          named &= !parts.back().doubtful();
        }
      return named ? root(reg) : mix(parts);
    }
    auto at = [&](unsigned i) -> const MachineOperand & { return mi.getOperand(i); };
    const unsigned n = mi.getNumExplicitOperands();

    // Bits of a double, or tags put on the addresses of a vector.
    if (StringRef x = name; !arm && (x.consume_front("V"), true) &&
                            (x.starts_with("PAND") || x.starts_with("ANDP") || x.starts_with("POR") ||
                             x.starts_with("ORP") || x.starts_with("PXOR") || x.starts_with("XORP")))
      if (auto c = poolLanes(mi)) {
        if (*c == uint64_t(1) << 63 || *c == ~(uint64_t(1) << 63))
          return number();
        if (isTag(*c) && x.contains("OR"))
          return root(reg);
      }

    // The address that a store writes back.
    if (arm && name.starts_with("STR") && (name.ends_with("pre") || name.ends_with("post")))
      return plus(read(at(2)), at(3).getImm());

    if (name == "ADD64rm" && birth(field(at(1)), field(&mi, 2)))
      return root(reg);

    // A word as memory holds it. The address may be written back.
    if (mi.mayLoad() && !mi.mayStore()) {
      // The address that a load writes back, beside what it loads.
      if (arm && name.starts_with("LDR") && (name.ends_with("pre") || name.ends_with("post")) &&
          at(0).getReg() == reg)
        return plus(read(at(2)), at(3).getImm());
      if (ofLoader(mi) && (name.starts_with("MOV") || name.starts_with("VMOV") ||
                           name.starts_with("LDR") || name.contains("BROADCAST")))
        return number();
      if (ofAllocator(mi)) {
        Word w = number();
        w.arena = true;
        if (name.starts_with("MOV") || name.starts_with("LD"))
          return w;
        if (name == "ADD64rm" && read(at(1)).arena)
          return root(reg);
      }
      // The thread pointer.
      if (name == "MOV64rm" && at(5).isReg() && at(5).getReg())
        return number();
      const bool moves = name.starts_with("MOV") || name.starts_with("VMOV") ||
                         name.starts_with("LDR") || name.starts_with("LDP") ||
                         name.starts_with("LDUR") || name.starts_with("LDN") ||
                         name.starts_with("LD1") || name.starts_with("LDAR") ||
                         name.starts_with("LDXR") || name.starts_with("LDAPR") ||
                         name.contains("BROADCAST");
      if (auto c = fromTable(mi)) {
        if (name == "ADD64rm")
          return plus(read(at(1)), *c);
        if (name == "SUB64rm")
          return plus(read(at(1)), -*c);
        if (name == "AND64rm")
          return masks(read(at(1)), *c);
        if (name == "OR64rm" || name == "XOR64rm")
          return tagged(read(at(1)), *c, reg);
        if (name == "MOV64rm" || name.contains("MOVSD"))
          return number();
      }
      if (floats(name) || counts(name) || name.contains("MOVZX") || name.contains("MOVSX") ||
          name.starts_with("LDRSW") || name.starts_with("LDURSW") || name == "LOAD_STACK_GUARD")
        return number();
      if (moves && !(name.contains("pre") || name.contains("post")) &&
          !name.starts_with("MOVHP") && !name.starts_with("MOVLP"))
        return root(reg);
      if (arm && (name.contains("pre") || name.contains("post")) && defAt != 0)
        return root(reg);
      // A mask over a word in memory: the word is the root.
      if (name.starts_with("BZHI64rm"))
        if (auto c = constant(mi.getOperand(mi.getNumExplicitOperands() - 1)))
          return masks(root(reg), *c >= 64 ? ~uint64_t(0) : (uint64_t(1) << *c) - 1);
      if (name.starts_with("OR64rm"))
        if (auto c = constant(at(1)))
          return tagged(root(reg), *c, reg);
      if (name.starts_with("ANDN64rm"))
        if (auto c = constant(at(1)))
          return masks(root(reg), ~uint64_t(*c));
      if (name.starts_with("AND64rm"))
        if (auto c = constant(at(1)))
          return masks(root(reg), *c);
      if (!moves && !weaves(name))
        ++odd[name];
      SmallVector<Word> parts{ofLoader(mi) || fromTable(mi) ? number() : root(reg)};
      const auto memory = memoryAt(mi);
      for (unsigned i = mi.getNumExplicitDefs(); i < n; ++i)
        if (at(i).isReg() && (memory ? i < *memory || i >= *memory + 5 : at(i).isTied()))
          parts.push_back(read(at(i)));
      return weaves(name) || moves ? lanes(parts) : mix(parts);
    }
    if (floats(name) || counts(name))
      return number();

    if (name == "LEA64r" || name == "LEA64_32r") {
      if (!at(1).isReg())
        return number();
      Word base = read(at(1)), index = read(at(3));
      // The address of a variable, of a thread or of a table.
      if (!at(4).isImm())
        return number();
      const bool scaled = at(2).getImm() != 1;
      const bool noIndex = !at(3).getReg(), noBase = !at(1).getReg();
      if (at(4).isImm()) {
        if (noIndex)
          return plus(base, at(4).getImm());
        if (noBase && !scaled)
          return plus(index, at(4).getImm());
        if (!scaled) {
          if (auto c = constant(at(3)))
            return plus(base, *c + at(4).getImm());
          if (auto c = constant(at(1)))
            return plus(index, *c + at(4).getImm());
        }
      }
      return scaled ? mix({base}) : mix({base, index});
    }
    if (name.starts_with("ADD64rr") && birth(field(at(1)), field(at(2))))
      return root(reg);
    if (name.starts_with("ADD64r") || name.starts_with("SUB64r"))
      if (n >= 3) {
        const bool minus = name[0] == 'S';
        if (!minus && constant(at(1)))
          return add(read(at(2)), read(at(1)), at(1), false, reg);
        return add(read(at(1)), read(at(2)), at(2), minus, reg);
      }
    if (name.starts_with("INC64r"))
      return plus(read(at(1)), 1);
    if (name.starts_with("DEC64r"))
      return plus(read(at(1)), -1);
    if (name.starts_with("ANDN64rr"))
      if (const MachineOperand *x = orZero(mi))
        return read(*x);
    // Two unknown words put together are the text of a short string. An
    // address that is added by `or` has the flag.
    if (name.starts_with("OR64rr") && !mi.getFlag(MachineInstr::Disjoint) && !constant(at(1)) &&
        !constant(at(2)))
      return number();
    if (name.starts_with("ANDN64rr"))
      if (auto c = constant(at(1)))
        return masks(read(at(2)), ~uint64_t(*c));
    if (name.starts_with("AND64r") || name.starts_with("BZHI64rr")) {
      for (unsigned i : {1u, 2u})
        if (auto c = constant(at(i))) {
          const uint64_t mask = name[0] == 'B' ? (*c >= 64 ? ~uint64_t(0) : (uint64_t(1) << *c) - 1)
                                               : uint64_t(*c);
          return masks(read(at(3 - i)), mask);
        }
    }
    if (name.starts_with("OR64r") || name.starts_with("XOR64r"))
      for (unsigned i : {1u, 2u})
        if (auto c = constant(at(i)))
          return tagged(read(at(3 - i)), *c, reg);
    if (name.starts_with("SHR64ri") || name.starts_with("SAR64ri")) {
      if (at(2).getImm() >= 48)
        return number();
    }
    // A shifted word names nothing and is no address. The one way back is the
    // pair that clears the tag, below.
    if (name.starts_with("SHL64ri") && at(2).getImm() != 16)
      return number();
    if (name.starts_with("SHLX64r") || name.starts_with("SHL64rCL") ||
        name.starts_with("SHRX64r") || name.starts_with("SHR64rCL") || name.starts_with("LSLV") ||
        name.starts_with("LSRV")) {
      const MachineInstr *up =
          at(1).isReg() && at(1).getReg().isVirtual() ? MRI->getVRegDef(at(1).getReg()) : nullptr;
      if (!up || !StringRef(TII->getName(up->getOpcode())).starts_with("SHL64"))
        return number();
    }
    if ((name.starts_with("SHR64ri") || name.starts_with("SHRX64ri")) && at(2).getImm() == 16) {
      const MachineInstr *up = at(1).getReg().isVirtual() ? MRI->getVRegDef(at(1).getReg()) : nullptr;
      if (up && StringRef(TII->getName(up->getOpcode())).starts_with("SHL64ri") &&
          up->getOperand(2).getImm() == 16)
        return low48(read(up->getOperand(1)));
    }
    if (name.starts_with("SHR64ri") || name.starts_with("SAR64ri"))
      if (!at(1).getReg().isVirtual() ||
          !StringRef(TII->getName(MRI->getVRegDef(at(1).getReg())->getOpcode())).starts_with("SHL64"))
        return number();
    if (arm) {
      if (name == "ADDXri" || name == "SUBXri" || name == "SUBSXri" || name == "ADDSXri") {
        if (!at(1).isReg() || !at(2).isImm())
          return number();
        const int64_t c = at(2).getImm() << at(3).getImm();
        return plus(read(at(1)), name[0] == 'S' ? -c : c);
      }
      if (name == "ADDXrr" && birth(field(at(1)), field(at(2))))
        return root(reg);
      if (name == "ADDXrr" || name == "SUBXrr" || name == "SUBSXrr" || name == "ADDSXrr")
        return add(read(at(1)), read(at(2)), at(2), name[0] == 'S', reg);
      if (name == "ADDXrs" || name == "SUBXrs")
        return mix({read(at(1)), at(3).getImm() ? number() : read(at(2))});
      if (name.starts_with("ADDXrx") || name.starts_with("SUBXrx"))
        return mix({read(at(1))});
      if (name == "MADDXrrr" || name == "MSUBXrrr")
        return mix({read(at(3))});
      if (name == "ANDXri" || name == "ANDSXri") {
        if (auto mask = armMask(at(2).getImm())) {
          return masks(read(at(1)), *mask);
        }
      }
      if (name == "ORRXrr" || name == "EORXrr")
        for (unsigned i : {1u, 2u})
          if (auto c = constant(at(i)))
            return tagged(read(at(3 - i)), *c, reg);
      if (name == "ORRXri" || name == "EORXri")
        if (auto c = armMask(at(2).getImm()))
          return tagged(read(at(1)), int64_t(*c), reg);
      // A tag over the low 48 bits of a word.
      if (name == "BFMXri" && at(3).getImm() == 0 && at(4).getImm() == 47)
        if (auto c = constant(at(1)); c && isTag(uint64_t(*c)))
          return root(reg);
      // max(x, 0): `x` or nothing.
      if (name == "BICXrs" && at(3).getImm() == 191 && at(1).getReg() == at(2).getReg())
        return read(at(1));
      // copysign: the size of the first, the sign of the second.
      if (name == "BSPv16i8")
        if (const MachineInstr *neg = MRI->getVRegDef(at(1).getReg());
            neg && TII->getName(neg->getOpcode()) == "FNEGv2f64")
          if (const MachineInstr *ones = MRI->getVRegDef(neg->getOperand(1).getReg());
              ones && TII->getName(ones->getOpcode()) == "MOVIv2d_ns" &&
              ones->getOperand(1).getImm() == 255)
            return read(at(2));
      if (name == "UBFMXri") {
        const int64_t r = at(2).getImm(), s = at(3).getImm();
        if (r == 0 && s == 47)
          return low48(read(at(1)));
        // Half of the pair that clears the tag, and the pair.
        if (r == 48 && s == 47)
          return mix({read(at(1))});
        if (r == 16 && s == 63 && at(1).getReg().isVirtual())
          if (const MachineInstr *up = MRI->getVRegDef(at(1).getReg()))
            if (TII->getName(up->getOpcode()) == "UBFMXri" && up->getOperand(2).getImm() == 48 &&
                up->getOperand(3).getImm() == 47)
              return low48(read(up->getOperand(1)));
        if (r > 0 && s >= r && s - r < 32)
          return number();
        if (r >= 48 && s >= r)
          return number();
        if (s < r) // a shift to the left: an index
          return number();
      }
      if (name == "ADRP" || name == "MOVaddr" || name == "MRS" || name.starts_with("MOVi") ||
          name.starts_with("CSET"))
        return number();
    }
    // A plain move between the register files.
    if ((name.contains("MOV") || name == "FMOVXDr" || name == "FMOVDXr") && !mi.mayStore()) {
      unsigned reads = 0;
      const MachineOperand *from = nullptr;
      for (const MachineOperand &op : mi.uses())
        if (op.isReg() && op.getReg() && !op.isImplicit())
          ++reads, from = &op;
      if (reads == 0)
        return number();
      if (reads == 1 && !name.contains("CMOV"))
        return read(*from);
    }
    SmallVector<Word> parts;
    bool any = false;
    for (const MachineOperand &op : mi.uses())
      if (op.isReg() && !op.isImplicit() && op.getReg()) {
        parts.push_back(read(op));
        any |= parts.back().kind == Word::Derived;
      }
    if (weaves(name) || name.starts_with("CMOV64") || name == "CSELXr" || name == "FCSELDrrr" ||
        name.contains("BLENDV") || mi.isSelect())
      return lanes(parts);
    if (any)
      ++odd[name];
    return mix(parts);
  }

  // Whole words side by side, or one of them.
  static Word lanes(ArrayRef<Word> parts) {
    Word w = mix(parts);
    if (w.kind != Word::Derived)
      return w;
    for (const Word &p : parts)
      if (p.kind == Word::Derived && !p.names())
        return w;
    unsigned derived = 0;
    const Word *one = nullptr;
    for (const Word &p : parts)
      if (p.kind == Word::Derived)
        ++derived, one = &p;
    if (derived == 1)
      return *one;
    w.exact = w.lanes = true;
    return w;
  }

  DenseSet<const MachineInstr *> joins;
  // What `d`, on a way into the phi `join`, has of the register `base`.
  static std::optional<Root> newest(const Word &d, unsigned base, unsigned join) {
    std::optional<Root> found;
    auto rank = [&](const Root &r) { return !r.join ? 0 : r.reg != join ? 1 : 2; };
    if (d.kind == Word::Derived)
      for (const Root &r : d.roots)
        if ((r.join ? r.at : r.reg) == base && (!found || rank(r) < rank(*found)))
          found = r;
    return found;
  }
  Word phi(const MachineInstr &mi) {
    const unsigned self = mi.getOperand(0).getReg().virtRegIndex();
    bool names = true, same = true, exactSame = true, numbers = true, any = false;
    const Word *first = nullptr;
    for (unsigned i = 1; i < mi.getNumOperands(); i += 2) {
      const MachineOperand &op = mi.getOperand(i);
      if (op.getReg().virtRegIndex() == self && op.getReg().isVirtual())
        continue;
      const MachineInstr *def = MRI->getVRegDef(op.getReg());
      if (def && def->isImplicitDef())
        continue;
      Word w = read(op);
      if (w.kind == Word::Unset)
        continue;
      any = true;
      if (w.kind == Word::Number) {
        same = false;
        continue;
      }
      numbers = false;
      names &= w.names();
      if (!first)
        first = &words[op.getReg().virtRegIndex()];
      else {
        same &= w.roots == first->roots;
        exactSame &= w == *first;
      }
    }
    if (!any)
      return Word();
    if (numbers)
      return number();
    // Final once it is one: every cycle of words runs through a phi, and with
    // two answers in turn the rounds would not end.
    if (joins.count(&mi) || !same) {
      if (!joins.count(&mi) && names)
        return root(mi.getOperand(0).getReg());
      joins.insert(&mi);
      Word w;
      w.kind = Word::Derived;
      // Those it had stay, so that the rounds end.
      std::set<unsigned> bases;
      for (const Root &r : words[self].roots)
        if (r.join && r.reg == self)
          bases.insert(r.at);
      for (unsigned i = 1; i < mi.getNumOperands(); i += 2)
        for (const Root &r : words[mi.getOperand(i).getReg().virtRegIndex()].roots)
          bases.insert(r.join ? r.at : r.reg);
      for (unsigned base : bases)
        w.roots.push_back({self, base, true});
      return w;
    }
    if (exactSame)
      return *first;
    if (names)
      return root(mi.getOperand(0).getReg());
    Word w = *first;
    w.exact = w.lanes = w.masked = false;
    w.offset = 0;
    return w;
  }

  // Whether the words `live`, each naming its object, name the one of `r`
  // between them: a phi for every type its owners have.
  bool together(const Root &r, const BitVector &live) {
    if (!r.join)
      return false;
    const MachineInstr *theirs = MRI->getVRegDef(Register::index2VirtReg(r.reg));
    SmallVector<const MachineInstr *> phis;
    for (unsigned o : live.set_bits()) {
      const Word &w = words[o];
      if (!w.names() || w.roots.size() != 1 || w.roots[0].join)
        continue;
      const MachineInstr *def = MRI->getVRegDef(Register::index2VirtReg(w.roots[0].reg));
      if (def && def->isPHI() && def->getParent() == theirs->getParent() &&
          !is_contained(phis, def))
        phis.push_back(def);
    }
    if (phis.size() < 2)
      return false;
    auto incoming = [](const MachineInstr *phi, const MachineBasicBlock *from) -> Register {
      for (unsigned j = 1; j < phi->getNumOperands(); j += 2)
        if (phi->getOperand(j + 1).getMBB() == from)
          return phi->getOperand(j).getReg();
      return Register();
    };
    for (unsigned i = 1; i < theirs->getNumOperands(); i += 2) {
      const Word &d = words[theirs->getOperand(i).getReg().virtRegIndex()];
      const auto q = newest(d, r.at, r.reg);
      if (!q)
        continue;
      const MachineBasicBlock *from = theirs->getOperand(i + 1).getMBB();
      const bool round = *q == r;
      bool all = true, any = false;
      for (const MachineInstr *phi : phis) {
        Register reg = incoming(phi, from);
        all &= reg == phi->getOperand(0).getReg();
        SmallVector<std::pair<unsigned, Root>, 4> assumed;
        any |= reg.isVirtual() && words[reg.virtRegIndex()].names() &&
               holds(words[reg.virtRegIndex()], *q, assumed);
      }
      if (!any && !(round && all))
        return false;
    }
    return true;
  }

  // Whether the owners that meet in `r` are all live themselves. One that is
  // made ahead of the phi on every way is still the one the phi took.
  bool each(const Root &r, const BitVector &live, const MachineDominatorTree &tree) {
    if (!r.join)
      return false;
    const MachineInstr *phi = MRI->getVRegDef(Register::index2VirtReg(r.reg));
    for (unsigned i = 1; i < phi->getNumOperands(); i += 2) {
      const Word &d = words[phi->getOperand(i).getReg().virtRegIndex()];
      const auto found = newest(d, r.at, r.reg);
      if (!found || *found == r)
        continue;
      const Root q = *found;
      const MachineInstr *def = MRI->getVRegDef(Register::index2VirtReg(q.reg));
      if (!def || !tree.properlyDominates(def->getParent(), phi->getParent()))
        return false;
      if (none_of(live.set_bits(), [&](unsigned o) {
            SmallVector<std::pair<unsigned, Root>, 4> assumed;
            return words[o].names() && holds(words[o], q, assumed);
          }))
        return false;
    }
    return true;
  }

  // Whether `w` (a word that names its object) names the object of `r`.
  bool holds(const Word &w, const Root &r, SmallVectorImpl<std::pair<unsigned, Root>> &assumed) {
    if (is_contained(w.roots, r))
      return true;
    if (!r.join || w.roots.size() != 1 || w.roots[0].join)
      return false;
    const unsigned p = w.roots[0].reg;
    for (auto &[reg, root] : assumed)
      if (reg == p && root == r)
        return true;
    const MachineInstr *mine = MRI->getVRegDef(Register::index2VirtReg(p));
    const MachineInstr *theirs = MRI->getVRegDef(Register::index2VirtReg(r.reg));
    if (!mine || !mine->isPHI() || mine->getParent() != theirs->getParent())
      return false;
    assumed.push_back({p, r});
    for (unsigned i = 1; i < theirs->getNumOperands(); i += 2) {
      const Word &d = words[theirs->getOperand(i).getReg().virtRegIndex()];
      const auto q = newest(d, r.at, r.reg);
      if (!q)
        continue;
      const MachineBasicBlock *from = theirs->getOperand(i + 1).getMBB();
      const Word *w = nullptr;
      for (unsigned j = 1; j < mine->getNumOperands(); j += 2)
        if (mine->getOperand(j + 1).getMBB() == from)
          w = &words[mine->getOperand(j).getReg().virtRegIndex()];
      if (!w || !w->names() || !holds(*w, *q, assumed))
        return false;
    }
    return true;
  }

  static bool isLeaf(const MachineInstr &call, const StringMap<bool> &collects) {
    for (const MachineOperand &op : call.operands()) {
      if (op.isSymbol())
        return true; // a library function the back end chose
      if (op.isGlobal()) {
        auto at = collects.find(op.getGlobal()->getName());
        return at != collects.end() && !at->second;
      }
      if (op.isRegMask())
        break;
    }
    return false;
  }
  static StringRef calleeOf(const MachineInstr &call) {
    for (const MachineOperand &op : call.operands())
      if (op.isGlobal())
        return op.getGlobal()->getName();
    return "?";
  }

  bool runOnMachineFunction(MachineFunction &MF) override {
    const char *path = std::getenv("PERRY_OWNER_CHECK");
    if (!path)
      return false;
    MRI = &MF.getRegInfo();
    TII = MF.getSubtarget().getInstrInfo();
    TRI = MF.getSubtarget().getRegisterInfo();
    arm = MF.getTarget().getTargetTriple().isAArch64();
    if (const char *dump = std::getenv("PERRY_OWNER_DUMP"))
      if (MF.getName().contains(dump))
        MF.print(errs());
    joins.clear();
    odd.clear();
    const unsigned regs = MRI->getNumVirtRegs();
    words.assign(regs, Word());
    addresses.clear();
    addresses.resize(regs);
    for (const MachineBasicBlock &block : MF)
      for (const MachineInstr &mi : block) {
        SmallVector<const MachineOperand *> bases;
        int64_t offset;
        bool scalable;
        LocationSize width = LocationSize::precise(0);
        if (mi.mayLoadOrStore() && !mi.isCall() && !mi.isInlineAsm() &&
            TII->getMemOperandsWithOffsetWidth(mi, bases, offset, scalable, width, TRI))
          for (const MachineOperand *base : bases)
            if (base->isReg() && base->getReg().isVirtual())
              addresses.set(base->getReg().virtRegIndex());
      }

    // What the IR says about the calls of this function, by callee: the mark
    // of a call that cannot collect is on the call.
    StringMap<bool> collects;
    for (const BasicBlock &block : MF.getFunction())
      for (const Instruction &inst : block)
        if (const auto *call = dyn_cast<CallBase>(&inst))
          if (const Function *to = dyn_cast<Function>(call->getCalledOperand()->stripPointerCasts()))
            collects[to->getName()] |= !to->isIntrinsic() && !call->hasFnAttr("gc-leaf-function") &&
                                       !to->hasFnAttribute("gc-leaf-function");

    ReversePostOrderTraversal<MachineFunction *> order(&MF);
    DenseMap<const MachineInstr *, unsigned> turns;
    unsigned rounds = 0;
    for (bool changed = true; changed;) {
      changed = false;
      if (++rounds > 10000)
        report_fatal_error("owner check: the words of a function do not settle");
      odd.clear();
      for (MachineBasicBlock *block : order)
        for (MachineInstr &mi : *block)
          for (unsigned i = 0; i < mi.getNumOperands(); ++i) {
            const MachineOperand &op = mi.getOperand(i);
            if (!op.isReg() || !op.isDef() || !op.getReg().isVirtual())
              continue;
            Word w = compute(mi, i);
            Word &old = words[op.getReg().virtRegIndex()];
            if (!(w == old)) {
              if (mi.isPHI() && ++turns[&mi] > 16)
                joins.insert(&mi);
              old = std::move(w);
              changed = true;
            }
          }
    }

    // The registers that matter: derived ones. Liveness by blocks.
    const unsigned blocks = MF.getNumBlockIDs();
    std::vector<BitVector> in(blocks), out(blocks);
    BitVector relevant(regs);
    for (unsigned r = 0; r < regs; ++r)
      if (words[r].kind == Word::Derived)
        relevant.set(r);
    auto back = [&](MachineBasicBlock &block, BitVector &live,
                    function_ref<void(MachineInstr &, BitVector &)> behind) {
      for (MachineInstr &mi : reverse(block)) {
        if (mi.isPHI())
          break;
        if (behind)
          behind(mi, live);
        for (const MachineOperand &op : mi.operands())
          if (op.isReg() && op.isDef() && op.getReg().isVirtual())
            live.reset(op.getReg().virtRegIndex());
        if (mi.isDebugInstr())
          continue;
        for (const MachineOperand &op : mi.operands())
          if (op.isReg() && op.isUse() && !op.isUndef() && op.getReg().isVirtual() &&
              relevant.test(op.getReg().virtRegIndex()))
            live.set(op.getReg().virtRegIndex());
      }
      for (MachineInstr &mi : block.phis())
        live.reset(mi.getOperand(0).getReg().virtRegIndex());
    };
    for (auto &b : in)
      b.resize(regs);
    for (auto &b : out)
      b.resize(regs);
    for (bool changed = true; changed;) {
      changed = false;
      for (MachineBasicBlock *block : post_order(&MF)) {
        BitVector live(regs);
        for (MachineBasicBlock *next : block->successors()) {
          live |= in[next->getNumber()];
          for (MachineInstr &p : next->phis())
            for (unsigned i = 1; i < p.getNumOperands(); i += 2)
              if (p.getOperand(i + 1).getMBB() == block &&
                  relevant.test(p.getOperand(i).getReg().virtRegIndex()))
                live.set(p.getOperand(i).getReg().virtRegIndex());
        }
        out[block->getNumber()] = live;
        back(*block, live, nullptr);
        if (live != in[block->getNumber()]) {
          in[block->getNumber()] = std::move(live);
          changed = true;
        }
      }
    }

    std::string text;
    raw_string_ostream line(text);
    unsigned calls = 0, leaves = 0, doubts = 0, bare = 0, arguments = 0, stored = 0, returned = 0;
    SmallSet<std::pair<unsigned, unsigned>, 16> seen;
    bool leaf = false;
    auto show = [&](StringRef kind, const MachineInstr &where, unsigned reg) {
      const MachineInstr *def = MRI->getVRegDef(Register::index2VirtReg(reg));
      line << MF.getName() << '\t' << kind << '\t'
           << (where.isCall() ? calleeOf(where) : TII->getName(where.getOpcode())) << "\tbb"
           << where.getParent()->getNumber() << '\t' << '%' << reg << '\t';
      std::string s;
      raw_string_ostream one(s);
      def->print(one, true, false, false, false);
      line << s << '\t';
      for (const Root &r : words[reg].roots) {
        line << '%' << r.reg << (r.join ? "j " : " ");
        const MachineInstr *from = MRI->getVRegDef(Register::index2VirtReg(r.reg));
        line << (from ? TII->getName(from->getOpcode()) : "?") << ' ';
      }
      line << '\n';
    };
    const MachineDominatorTree tree(MF);
    auto covered = [&](unsigned d, const BitVector &live) {
      for (const Root &r : words[d].roots) {
        bool found = false;
        for (unsigned o : live.set_bits()) {
          SmallVector<std::pair<unsigned, Root>, 4> assumed;
          if (words[o].names() && holds(words[o], r, assumed)) {
            found = true;
            break;
          }
        }
        if (!found && !together(r, live) && !each(r, live, tree))
          return false;
      }
      return true;
    };
    for (MachineBasicBlock *block : order) {
      BitVector live = out[block->getNumber()];
      const MachineInstr *call = nullptr;
      leaf = false;
      BitVector over;
      back(*block, live, [&](MachineInstr &mi, BitVector &live) {
        if (mi.isCall()) {
          call = nullptr;
          leaf = isLeaf(mi, collects);
          if (leaf) {
            ++leaves;
          } else {
            ++calls;
            call = &mi;
            over = live;
            for (unsigned d : live.set_bits())
              if (words[d].doubtful()) {
                ++doubts;
                if (!covered(d, live)) {
                  ++bare;
                  if (seen.insert({d, 0}).second)
                    show("bare", mi, d);
                }
              }
          }
        }
        if (mi.isDebugInstr() || mi.isFakeUse())
          return;
        // An argument in a register, a return value.
        if (mi.isCopy() && mi.getOperand(0).getReg().isPhysical()) {
          Word w = read(mi.getOperand(1));
          if (!w.doubtful() || leaf)
            return;
          const unsigned d = mi.getOperand(1).getReg().virtRegIndex();
          if (call) {
            const bool tail = call->isReturn();
            if (tail || !covered(d, over)) {
              ++arguments;
              show(tail ? "tailarg" : "argument", *call, d);
            }
          } else if (!block->empty() && block->back().isReturn()) {
            ++returned;
            show("returned", mi, d);
          }
          return;
        }
        if (mi.mayStore() && !mi.isCall() && !mi.isInlineAsm()) {
          // The value is not among the address operands.
          StringRef name = TII->getName(mi.getOpcode());
          const unsigned from = arm ? 0 : name.contains("mr") ? 5 : mi.getNumExplicitOperands();
          const unsigned to = arm ? (name.starts_with("STP") ? 2 : 1) : mi.getNumExplicitOperands();
          for (unsigned i = from; i < to; ++i)
            if (mi.getOperand(i).isReg() && mi.getOperand(i).isUse() &&
                read(mi.getOperand(i)).doubtful()) {
              ++stored;
              show("stored", mi, mi.getOperand(i).getReg().virtRegIndex());
            }
        }
      });
    }
    line << MF.getName() << "\tsum\tcalls=" << calls << " leaves=" << leaves << " doubts=" << doubts
         << " bare=" << bare << " arguments=" << arguments << " stored=" << stored
         << " returned=" << returned << " odd=";
    for (const auto &entry : odd)
      line << entry.first() << ':' << entry.second << ',';
    line << '\n';
    std::error_code failed;
    raw_fd_ostream file(path, failed, sys::fs::CD_OpenAlways, sys::fs::FA_Write,
                        sys::fs::OF_Append);
    if (failed)
      report_fatal_error("PERRY_OWNER_CHECK: the file cannot be written");
    file.SetBufferSize(line.str().size() + 1);
    file << line.str();
    return false;
  }
};

char OwnerCheck::ID = 0;

} // namespace

llvm::Pass *perryOwnerCheck() { return new OwnerCheck(); }

extern "C" void perry_llvm_owner_check_operands(const uint64_t *values, size_t count) {
  operandTable = ArrayRef(values, count);
}
