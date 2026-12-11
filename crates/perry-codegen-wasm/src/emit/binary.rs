//! Operators that are inline f64 code on plain numbers and a JS bridge otherwise.

use super::*;

/// Number-only instructions of a guarded operator: `convert` runs after each operand
/// is loaded as f64, `finish` after all of them and leaves the i64 result.
pub(super) struct NumericOp {
    pub(super) convert: &'static [Instruction<'static>],
    pub(super) finish: Vec<Instruction<'static>>,
}

impl NumericOp {
    pub(super) fn f64(op: Instruction<'static>) -> Self {
        Self {
            convert: &[],
            finish: vec![op, Instruction::I64ReinterpretF64],
        }
    }

    /// A relational operator: its i32 result becomes a NaN-boxed boolean.
    pub(super) fn relational(op: Instruction<'static>) -> Self {
        Self {
            convert: &[],
            finish: vec![
                op,
                Instruction::If(wasm_encoder::BlockType::Result(ValType::I64)),
                Instruction::I64Const(TAG_TRUE as i64),
                Instruction::Else,
                Instruction::I64Const(TAG_FALSE as i64),
                Instruction::End,
            ],
        }
    }

    /// A bitwise operator on i32 operands. Only `>>>` widens its result unsigned: it
    /// is ToUint32, so `x >>> 0` of a negative `x` is positive.
    pub(super) fn bitwise(ops: &[Instruction<'static>], unsigned: bool) -> Self {
        let mut finish = ops.to_vec();
        finish.push(if unsigned {
            Instruction::F64ConvertI32U
        } else {
            Instruction::F64ConvertI32S
        });
        finish.push(Instruction::I64ReinterpretF64);
        Self {
            convert: &[Instruction::I64TruncSatF64S, Instruction::I32WrapI64],
            finish,
        }
    }
}

impl<'a> FuncEmitCtx<'a> {
    /// An operator that is inline f64 code when no operand is NaN-boxed, and otherwise
    /// the `bridge`, which applies the JS operator to the decoded values: a bigint, a
    /// string or an object's `valueOf` takes the bridge, a plain number never does.
    pub(super) fn emit_guarded_numeric(
        &mut self,
        func: &mut Function,
        operands: &[&Expr],
        bridge: &str,
        op: NumericOp,
    ) {
        let count = operands.len() as u32;
        self.emit_frame_begin(func, count);
        for (slot, operand) in operands.iter().enumerate() {
            self.emit_store_arg(func, slot as u32, operand);
        }
        self.emit_guarded_frame(func, count, bridge, op);
    }

    /// `++` / `--` of the i64 on the stack, leaving the updated value: f64 ±1 for a
    /// plain number, else `js_inc` / `js_dec`, so a bigint steps by `1n` and a string,
    /// `null` or boolean is converted first, as JS does.
    pub(super) fn emit_guarded_step(&mut self, func: &mut Function, increment: bool) {
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        self.emit_frame_begin(func, 1);
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_store_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        let (bridge, step) = if increment {
            ("js_inc", Instruction::F64Add)
        } else {
            ("js_dec", Instruction::F64Sub)
        };
        let op = NumericOp {
            convert: &[],
            finish: vec![f64_const(1.0), step, Instruction::I64ReinterpretF64],
        };
        self.emit_guarded_frame(func, 1, bridge, op);
    }

    /// The guard and both branches of a guarded operator whose `count` operands are
    /// already stored in the open frame.
    fn emit_guarded_frame(&mut self, func: &mut Function, count: u32, bridge: &str, op: NumericOp) {
        // Every NaN-boxed tag lies in 0x7FFC..=0x7FFF, the values whose top 14 bits are set.
        for slot in 0..count {
            self.emit_slot_load(func, slot);
            func.instruction(&Instruction::I64Const(50));
            func.instruction(&Instruction::I64ShrU);
            func.instruction(&Instruction::I64Const(0x1FFF));
            func.instruction(&Instruction::I64Eq);
            if slot > 0 {
                func.instruction(&Instruction::I32Or);
            }
        }
        func.instruction(&Instruction::I32Eqz);
        func.instruction(&Instruction::If(wasm_encoder::BlockType::Result(
            ValType::I64,
        )));
        self.block_depth += 1;
        for slot in 0..count {
            self.emit_slot_load(func, slot);
            func.instruction(&Instruction::F64ReinterpretI64);
            for convert in op.convert {
                func.instruction(convert);
            }
        }
        for finish in &op.finish {
            func.instruction(finish);
        }
        // The bridge call below closes the frame; this branch pops it itself.
        let sp = self.emitter.nan_temp_global;
        func.instruction(&Instruction::GlobalGet(sp));
        func.instruction(&Instruction::I32Const((count * 8) as i32));
        func.instruction(&Instruction::I32Sub);
        func.instruction(&Instruction::GlobalSet(sp));
        func.instruction(&Instruction::Else);
        self.emit_memcall(func, bridge, count);
        self.block_depth -= 1;
        func.instruction(&Instruction::End);
    }

    fn emit_slot_load(&self, func: &mut Function, slot: u32) {
        self.emit_slot_addr(func, slot);
        func.instruction(&Instruction::I64Load(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
    }
}
