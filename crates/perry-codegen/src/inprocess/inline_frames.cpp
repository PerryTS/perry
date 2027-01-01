// R-INLINE-FRAMES: the inline-frame section, written at emission.
//
// `inline_frames.rs` `stamp` gives each inlined call that can record frames a
// location whose scope is a lexical-block-file with discriminator = the
// 1-based index of its chain, inside a lexical block only perry creates (the
// blocks named by the module's `perry.inline.chains`). Here an
// `AsmPrinterHandler` puts a label after each such call (the label IS the
// return address) and, at the end of the function, writes one record per
// inlined frame:
//
//   i32 return address - address of this word
//   i32 function entry - address of this word      (innermost frame first)
//
// A discriminator of the unit's own debug info is not a chain: only a
// location directly in a block-file of a perry block is. A location that is
// inside a perry block in any other form has lost its chain (two calls were
// merged) and fails the compile.
//
// Per object format (`perry-runtime/src/error_inline_frames.rs` reads it):
// - ELF: `perry_inl`, flags "ao" (allocated, link-ordered to the function's
//   section, in its group if it has one). The linker places link-ordered
//   input sections in the order of the sections they name, and a function's
//   records ascend, so the output section is sorted by return address:
//   a binary search between `__start_perry_inl` and `__stop_perry_inl`.
//   The function's section names its records too (a relocation that writes
//   nothing). GNU ld visits link-ordered sections in one pass after it has
//   marked what the roots reach: a function only the records name would
//   become live in that pass, behind its own function record
//   (`fn_record.rs`), which was dropped, and the frame had no name.
// - Mach-O: `__TEXT,__perry_inl`, live-support, one linker-private atom per
//   function. No order is promised: a linear scan between
//   `section$start$__TEXT$__perry_inl` and `section$end$...`. The word
//   behind the function that names its atom is there for the same reason as
//   the relocation on ELF: Apple's ld visits live-support atoms in one pass.
// - COFF: `.pinl$m`, associated with the function's COMDAT if it has one. No
//   order is promised: a linear scan between the runtime's `.pinl$a` and
//   `.pinl$z`. On Win64 the printer may put a one-byte `nop` behind a call,
//   inside the same instruction, so there the label is the return address
//   or the byte after it (the reader accepts both; no other return address
//   can lie one byte away).
// No statepoint, no stack map, no GC strategy.
//
// The codegen pipeline is LLVM's own (`addPassesToEmitFile`), unchanged: the
// pass manager it fills is tapped for the one pass that is the printer
// (`Tap`), and the handler is added to that printer. A unit with chains
// therefore runs the passes of every other unit, whatever LLVM's entry adds.

#include "llvm-c/Core.h"
#include "llvm/ADT/SmallString.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/BinaryFormat/COFF.h"
#include "llvm/BinaryFormat/ELF.h"
#include "llvm/BinaryFormat/MachO.h"
#include "llvm/CodeGen/AsmPrinter.h"
#include "llvm/CodeGen/AsmPrinterHandler.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineModuleInfo.h"
#include "llvm/CodeGen/Passes.h"
#include "llvm/IR/DebugInfoMetadata.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/MC/MCSectionCOFF.h"
#include "llvm/MC/MCSectionELF.h"
#include "llvm/MC/MCSectionMachO.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/MCSymbolELF.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"

#include <cstring>
#include <string>
#include <vector>

#include "dead_words.h"

using namespace llvm;

namespace {

typedef std::vector<std::vector<std::string>> ChainTable;

class InlineFrames : public AsmPrinterHandler {
  AsmPrinter &Printer;
  const ChainTable &Chains;
  std::string &Error;
  // The lexical blocks perry created to carry chains.
  SmallPtrSet<const Metadata *, 16> Carriers;
  const MachineInstr *Current = nullptr;
  // (label after the call, chain index from 1), in emission order.
  std::vector<std::pair<MCSymbol *, unsigned>> Sites;

  void fail(const MachineFunction *MF, const Twine &what) {
    if (Error.empty())
      Error = ("R-INLINE-FRAMES: " + what + " in `" + MF->getName() + "`").str();
  }

public:
  InlineFrames(AsmPrinter &Printer, const Module &M, const ChainTable &Chains,
               std::string &Error)
      : Printer(Printer), Chains(Chains), Error(Error) {
    if (const NamedMDNode *Blocks = M.getNamedMetadata("perry.inline.chains"))
      for (const MDNode *Block : Blocks->operands())
        Carriers.insert(Block);
  }

  // The chain a location carries (from 1), 0 for none. `Lost` when the
  // location lies in a perry block without being a chain's own location.
  unsigned chainOf(const DILocation *Loc, bool &Lost) const {
    const Metadata *Scope = Loc->getRawScope();
    if (const auto *Tagged = dyn_cast<DILexicalBlockFile>(Scope))
      if (Carriers.count(Tagged->getRawScope())) {
        Lost = Tagged->getDiscriminator() == 0;
        return Tagged->getDiscriminator();
      }
    for (const Metadata *At = Scope; At;) {
      if (Carriers.count(At)) {
        Lost = true;
        return 0;
      }
      const auto *Block = dyn_cast<DILexicalBlockBase>(At);
      At = Block ? Block->getRawScope() : nullptr;
    }
    return 0;
  }

  void endModule() override {}
  void beginFunction(const MachineFunction *) override { Sites.clear(); }
  void beginInstruction(const MachineInstr *MI) override { Current = MI; }

  void endInstruction() override {
    const MachineInstr *MI = Current;
    Current = nullptr;
    if (!MI || !MI->isCall())
      return;
    const DebugLoc &Loc = MI->getDebugLoc();
    if (!Loc)
      return;
    const MachineFunction *MF = MI->getMF();
    bool Lost = false;
    unsigned Chain = chainOf(Loc.get(), Lost);
    if (Lost)
      return fail(MF, "a call lost its inline chain (calls of different chains were merged)");
    if (Chain == 0)
      return;
    if (Chain > Chains.size())
      return fail(MF, "a call names chain " + Twine(Chain) + " of " + Twine(Chains.size()));
    // A call that does not return here has no return address to key.
    if (MI->isReturn())
      return fail(MF, "a call with an inline chain was emitted as a tail call");
    MCSymbol *After = Printer.OutContext.createTempSymbol("perry_ra");
    Printer.OutStreamer->emitLabel(After);
    Sites.push_back({After, Chain});
  }

  void endFunction(const MachineFunction *MF) override {
    if (Sites.empty())
      return;
    MCContext &Context = Printer.OutContext;
    MCStreamer &Out = *Printer.OutStreamer;
    const Triple &TT = MF->getTarget().getTargetTriple();
    MCSection *Section = nullptr;
    MCSymbol *Atom = nullptr;
    if (TT.isOSBinFormatELF()) {
      const auto *Text = static_cast<const MCSectionELF *>(MF->getSection());
      unsigned Flags = ELF::SHF_ALLOC | ELF::SHF_LINK_ORDER;
      const MCSymbolELF *Group = Text->getGroup();
      if (Group)
        Flags |= ELF::SHF_GROUP;
      Section = Context.getELFSection(
          "perry_inl", ELF::SHT_PROGBITS, Flags, 0, Group, /*IsComdat=*/true,
          Text->getUniqueID(), static_cast<const MCSymbolELF *>(Text->getBeginSymbol()));
    } else if (TT.isOSBinFormatMachO()) {
      Section = Context.getMachOSection("__TEXT", "__perry_inl",
                                        MachO::S_REGULAR | MachO::S_ATTR_LIVE_SUPPORT,
                                        SectionKind::getReadOnly());
      // The function's records are one atom: dead with the function.
      Atom = Context.createLinkerPrivateSymbol("perry_inl$" + MF->getName());
      Out.switchSection(MF->getSection());
      Out.emitValueToAlignment(Align(4));
      MCSymbol *Here = Context.createTempSymbol("perry_inl_of");
      Out.emitLabel(Here);
      Out.emitValue(MCBinaryExpr::createSub(MCSymbolRefExpr::create(Atom, Context),
                                            MCSymbolRefExpr::create(Here, Context), Context),
                    4);
    } else {
      MCSectionCOFF *Records = Context.getCOFFSection(
          ".pinl$m", COFF::IMAGE_SCN_CNT_INITIALIZED_DATA | COFF::IMAGE_SCN_MEM_READ);
      const auto *Text = static_cast<const MCSectionCOFF *>(MF->getSection());
      Section = Context.getAssociativeCOFFSection(Records, Text->getCOMDATSymbol(),
                                                  MF->getFunctionNumber());
    }
    const Module *M = MF->getFunction().getParent();
    MCSymbol *Named = nullptr;
    if (TT.isOSBinFormatELF()) {
      Named = Context.createTempSymbol("perry_inl_of");
      Out.emitRelocDirective(*MCSymbolRefExpr::create(Printer.CurrentFnSym, Context),
                             "BFD_RELOC_NONE", MCSymbolRefExpr::create(Named, Context));
    }
    Out.pushSection();
    Out.switchSection(Section);
    Out.emitValueToAlignment(Align(4));
    if (Named)
      Out.emitLabel(Named);
    if (Atom)
      Out.emitLabel(Atom);
    auto word = [&](const MCSymbol *To) {
      MCSymbol *Here = Context.createTempSymbol("perry_inl");
      Out.emitLabel(Here);
      // The plain difference, a relocation the linker resolves: the two
      // labels lie in different sections (`emitLabelDifference` would make
      // it an assembly-time constant on Mach-O).
      Out.emitValue(MCBinaryExpr::createSub(MCSymbolRefExpr::create(To, Context),
                                            MCSymbolRefExpr::create(Here, Context), Context),
                    4);
    };
    for (const auto &[After, Chain] : Sites) {
      for (const std::string &Name : Chains[Chain - 1]) {
        const GlobalValue *Frame = M->getNamedValue(Name);
        word(After);
        word(Frame ? Printer.getSymbol(Frame) : Context.getOrCreateSymbol(Name));
      }
    }
    Out.popSection();
    Sites.clear();
  }
};

char *message(const std::string &text) { return strdup(text.c_str()); }

// The pass manager `addPassesToEmitFile` fills, seen from outside: every
// pass goes on to `To` unchanged, but for LLVM's local stack slot allocation,
// which `dead_words.cpp` runs only in functions without a mark; the passes of `dead_words.cpp` go in ahead
// of and behind frame lowering (they touch only functions that hold a mark),
// and the target's assembly printer is remembered on its way. A printer is known by its pass ID (`Printer`, the ID
// of a printer this target creates): the ID names the class.
class Tap : public legacy::PassManagerBase {
  legacy::PassManagerBase &To;
  AnalysisID Printer;

public:
  AsmPrinter *Found = nullptr;
  unsigned Count = 0;
  // Whether the first pass of `dead_words.cpp` is in.
  bool Ahead = false;
  // Every pass, in order, for `perry_llvm_emission_passes`.
  std::string *Names;

  Tap(legacy::PassManagerBase &To, AnalysisID Printer, std::string *Names = nullptr)
      : To(To), Printer(Printer), Names(Names) {}

  void add(Pass *P) override {
    if (P->getPassID() == &LocalStackSlotAllocationID) {
      delete P;
      P = perryLocalSlots();
    }
    // Read first: a pass manager deletes an analysis it already holds.
    if (P->getPassID() == Printer) {
      Found = static_cast<AsmPrinter *>(P);
      ++Count;
    }
    if (P->getPassID() == &ProcessImplicitDefsID) {
      add(perryOwnerMarks());
      if (std::getenv("PERRY_OWNER_CHECK"))
        add(perryOwnerCheck());
    }
    // Behind the register allocator, while spill slots are frame indices.
    if (!Ahead && (P->getPassID() == &ShrinkWrapID || P->getPassID() == &PrologEpilogCodeInserterID)) {
      Ahead = true;
      add(perryDeadWalkWords());
    }
    if (Names) {
      *Names += P->getPassName();
      *Names += '\n';
    }
    const bool frames = P->getPassID() == &PrologEpilogCodeInserterID;
    To.add(P);
    if (frames)
      add(perryDeadFrameGaps());
  }
};

// The pass ID of `machine`'s assembly printer: that of a printer made as
// `addPassesToEmitFile` makes its own, and dropped unused.
AnalysisID printerID(TargetMachine &machine, CodeGenFileType type, std::string &failure) {
  MachineModuleInfo info(&machine);
  SmallString<0> bytes;
  raw_svector_ostream stream(bytes);
  auto streamer = machine.createMCStreamer(stream, nullptr, type, info.getContext());
  if (!streamer) {
    failure = toString(streamer.takeError());
    return nullptr;
  }
  std::unique_ptr<AsmPrinter> printer(
      machine.getTarget().createAsmPrinter(machine, std::move(*streamer)));
  if (!printer) {
    failure = "the target has no assembly printer";
    return nullptr;
  }
  return printer->getPassID();
}

} // namespace

// The object (or assembly text) of `module` through LLVM's own entry
// (`addPassesToEmitFile`, called as `LLVMTargetMachineEmitToMemoryBuffer`
// calls it). With `chains` (one chain a line, its functions innermost first,
// separated by commas) the printer that entry created also gets the handler
// that writes the inline-frame section; nothing else differs from a unit
// emitted without one. Fails when the entry does not add exactly one printer.
extern "C" bool perry_llvm_emit_with_inline_frames(void *machineRef, LLVMModuleRef moduleRef,
                                                   bool object, const char *chains,
                                                   size_t chainsLen, LLVMMemoryBufferRef *out,
                                                   char **error) {
  auto *machine = static_cast<TargetMachine *>(machineRef);
  Module *module = unwrap(moduleRef);
  const Triple &triple = machine->getTargetTriple();
  if (!triple.isOSBinFormatELF() && !triple.isOSBinFormatMachO() && !triple.isOSBinFormatCOFF()) {
    *error = message("the inline-frame section is written for ELF, Mach-O and COFF only");
    return true;
  }
  ChainTable table;
  StringRef rest(chains, chainsLen);
  while (!rest.empty()) {
    StringRef line;
    std::tie(line, rest) = rest.split('\n');
    std::vector<std::string> chain;
    while (!line.empty()) {
      StringRef name;
      std::tie(name, line) = line.split(',');
      chain.push_back(name.str());
    }
    table.push_back(std::move(chain));
  }

  CodeGenFileType type = object ? CodeGenFileType::ObjectFile : CodeGenFileType::AssemblyFile;
  std::string failure;
  AnalysisID id = printerID(*machine, type, failure);
  if (!id) {
    *error = message(failure);
    return true;
  }
  module->setDataLayout(machine->createDataLayout());
  SmallString<0> bytes;
  raw_svector_ostream stream(bytes);
  {
    legacy::PassManager passes;
    Tap tap(passes, id);
    if (machine->addPassesToEmitFile(tap, stream, nullptr, type)) {
      *error = message("TargetMachine can't emit a file of this type");
      return true;
    }
    if (tap.Count != 1) {
      *error = message("R-INLINE-FRAMES: LLVM's emission adds " + std::to_string(tap.Count) +
                       " assembly printers, not one");
      return true;
    }
    AsmPrinter *printer = tap.Found;
    if (chains)
      printer->addAsmPrinterHandler(
          std::make_unique<InlineFrames>(*printer, *module, table, failure));
    passes.run(*module);
    // An error of the object writer (a section or relocation it cannot
    // write) leaves an empty or partial object and is otherwise silent.
    if (failure.empty() && printer->OutContext.hadError())
      failure = "R-INLINE-FRAMES: the object writer reported an error";
  }
  if (!failure.empty()) {
    *error = message(failure);
    return true;
  }
  *out = LLVMCreateMemoryBufferWithMemoryRangeCopy(bytes.data(), bytes.size(), "");
  return false;
}

// The passes LLVM's entry adds for `machine`, one name a line, as the tap of
// `perry_llvm_emit_with_inline_frames` sees them, and how many of them are
// the printer (tests).
extern "C" unsigned perry_llvm_emission_passes(void *machineRef, bool object, char **names) {
  auto *machine = static_cast<TargetMachine *>(machineRef);
  CodeGenFileType type = object ? CodeGenFileType::ObjectFile : CodeGenFileType::AssemblyFile;
  std::string failure, list;
  AnalysisID id = printerID(*machine, type, failure);
  SmallString<0> bytes;
  raw_svector_ostream stream(bytes);
  legacy::PassManager passes;
  Tap tap(passes, id, &list);
  if (!id || machine->addPassesToEmitFile(tap, stream, nullptr, type))
    return 0;
  *names = message(list);
  return tap.Count;
}

extern "C" void perry_llvm_drop_inline_chain_carriers(LLVMModuleRef moduleRef) {
  Module *module = unwrap(moduleRef);
  if (NamedMDNode *blocks = module->getNamedMetadata("perry.inline.chains"))
    module->eraseNamedMetadata(blocks);
}
