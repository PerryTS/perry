#include "lld/Common/Driver.h"
#include "llvm/Support/raw_ostream.h"

#include <vector>

LLD_HAS_DRIVER(wasm)

// Runs lld's wasm driver on `argv` (argv[0] is ignored) and returns its exit
// code. lld exits the process on a fatal error, so Perry calls this only in a
// child process of its own (`src/embedded_wasm_ld.rs`).
extern "C" int perry_embedded_wasm_ld(int argc, const char **argv) {
  std::vector<const char *> args(argv, argv + argc);
  args[0] = "wasm-ld";
  lld::Result result = lld::lldMain(args, llvm::outs(), llvm::errs(),
                                    {{lld::Wasm, &lld::wasm::link}});
  llvm::outs().flush();
  llvm::errs().flush();
  return result.retCode;
}

// lld's driver initializes every target LLVM was built with, which would link
// every LLVM backend into perry (about 59 MB on macOS ARM64). lld needs a
// target only for LTO, and Perry never gives it bitcode, so the backends perry
// does not emit for (perry-codegen's `inprocess::global_init`) get empty
// initializers. On Linux llvm-sys's own initializers already link every
// TargetInfo and TargetMC, so a stub of those would be a duplicate symbol.
// Defined beside the entry point, these resolve before the linker reaches
// LLVM's archives; a backend missing here is only linked in.
#if defined(__APPLE__)
#define PERRY_UNUSED_TARGET_INFO(T)                                            \
  extern "C" void LLVMInitialize##T##TargetInfo() {}                           \
  extern "C" void LLVMInitialize##T##TargetMC() {}
#else
#define PERRY_UNUSED_TARGET_INFO(T)
#endif
#define PERRY_UNUSED_TARGET(T)                                                 \
  PERRY_UNUSED_TARGET_INFO(T)                                                  \
  extern "C" void LLVMInitialize##T##Target() {}                               \
  extern "C" void LLVMInitialize##T##AsmPrinter() {}                           \
  extern "C" void LLVMInitialize##T##AsmParser() {}
PERRY_UNUSED_TARGET(AMDGPU)
PERRY_UNUSED_TARGET(ARM)
PERRY_UNUSED_TARGET(AVR)
PERRY_UNUSED_TARGET(BPF)
PERRY_UNUSED_TARGET(Hexagon)
PERRY_UNUSED_TARGET(Lanai)
PERRY_UNUSED_TARGET(LoongArch)
PERRY_UNUSED_TARGET(Mips)
PERRY_UNUSED_TARGET(MSP430)
PERRY_UNUSED_TARGET(NVPTX)
PERRY_UNUSED_TARGET(PowerPC)
PERRY_UNUSED_TARGET(RISCV)
PERRY_UNUSED_TARGET(Sparc)
PERRY_UNUSED_TARGET(SPIRV)
PERRY_UNUSED_TARGET(SystemZ)
PERRY_UNUSED_TARGET(VE)
PERRY_UNUSED_TARGET(XCore)
