// The official Windows LLVM-C import library exports per-target initializers,
// but not the aggregate/native functions used by llvm-sys and Inkwell.
// Keep these wrappers aligned with the x86/AArch64 targets enabled for Windows
// in perry-codegen/Cargo.toml.

extern "C" {
void LLVMInitializeAArch64AsmParser();
void LLVMInitializeAArch64AsmPrinter();
void LLVMInitializeAArch64Disassembler();
void LLVMInitializeAArch64Target();
void LLVMInitializeAArch64TargetInfo();
void LLVMInitializeAArch64TargetMC();
void LLVMInitializeX86AsmParser();
void LLVMInitializeX86AsmPrinter();
void LLVMInitializeX86Disassembler();
void LLVMInitializeX86Target();
void LLVMInitializeX86TargetInfo();
void LLVMInitializeX86TargetMC();

void LLVM_InitializeAllTargetInfos() {
  LLVMInitializeAArch64TargetInfo();
  LLVMInitializeX86TargetInfo();
}

void LLVM_InitializeAllTargets() {
  LLVMInitializeAArch64Target();
  LLVMInitializeX86Target();
}

void LLVM_InitializeAllTargetMCs() {
  LLVMInitializeAArch64TargetMC();
  LLVMInitializeX86TargetMC();
}

void LLVM_InitializeAllAsmPrinters() {
  LLVMInitializeAArch64AsmPrinter();
  LLVMInitializeX86AsmPrinter();
}

void LLVM_InitializeAllAsmParsers() {
  LLVMInitializeAArch64AsmParser();
  LLVMInitializeX86AsmParser();
}

void LLVM_InitializeAllDisassemblers() {
  LLVMInitializeAArch64Disassembler();
  LLVMInitializeX86Disassembler();
}

int LLVM_InitializeNativeTarget() {
  LLVMInitializeX86TargetInfo();
  LLVMInitializeX86Target();
  LLVMInitializeX86TargetMC();
  return 0;
}

int LLVM_InitializeNativeAsmPrinter() {
  LLVMInitializeX86AsmPrinter();
  return 0;
}

int LLVM_InitializeNativeAsmParser() {
  LLVMInitializeX86AsmParser();
  return 0;
}

int LLVM_InitializeNativeDisassembler() {
  LLVMInitializeX86Disassembler();
  return 0;
}
}
