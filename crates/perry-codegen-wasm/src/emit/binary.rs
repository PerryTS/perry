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
        for operand in operands {
            self.emit_expr(func, operand);
        }
        // Every operand is evaluated, so nothing else can reuse these scratch locals
        // before the guard below has read them.
        let locals = match operands.len() {
            1 => vec![self.temp_store_local],
            2 => vec![self.temp_local, self.temp_store_local],
            n => unreachable!("guarded operator with {n} operands"),
        };
        for &local in locals.iter().rev() {
            func.instruction(&Instruction::LocalSet(local));
        }
        self.emit_guarded_locals(func, &locals, bridge, op);
    }

    /// `++` / `--` of the i64 on the stack, leaving the updated value: f64 ±1 for a
    /// plain number, else `js_inc` / `js_dec`, so a bigint steps by `1n` and a string,
    /// `null` or boolean is converted first, as JS does. Callers may keep `temp_local`
    /// live across it.
    pub(super) fn emit_guarded_step(&mut self, func: &mut Function, increment: bool) {
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        let (bridge, step) = if increment {
            ("js_inc", Instruction::F64Add)
        } else {
            ("js_dec", Instruction::F64Sub)
        };
        let op = NumericOp {
            convert: &[],
            finish: vec![f64_const(1.0), step, Instruction::I64ReinterpretF64],
        };
        self.emit_guarded_locals(func, &[self.temp_store_local], bridge, op);
    }

    /// The guard and both branches of a guarded operator whose operands are in
    /// `locals`. Only the bridge branch opens a frame: the number branch reads the
    /// locals and touches no memory.
    fn emit_guarded_locals(
        &mut self,
        func: &mut Function,
        locals: &[u32],
        bridge: &str,
        op: NumericOp,
    ) {
        // Every NaN-boxed tag lies in 0x7FFC..=0x7FFF, the values whose top 14 bits are set.
        for (i, &local) in locals.iter().enumerate() {
            func.instruction(&Instruction::LocalGet(local));
            func.instruction(&Instruction::I64Const(50));
            func.instruction(&Instruction::I64ShrU);
            func.instruction(&Instruction::I64Const(0x1FFF));
            func.instruction(&Instruction::I64Eq);
            if i > 0 {
                func.instruction(&Instruction::I32Or);
            }
        }
        func.instruction(&Instruction::I32Eqz);
        func.instruction(&Instruction::If(wasm_encoder::BlockType::Result(
            ValType::I64,
        )));
        self.block_depth += 1;
        for &local in locals {
            func.instruction(&Instruction::LocalGet(local));
            func.instruction(&Instruction::F64ReinterpretI64);
            for convert in op.convert {
                func.instruction(convert);
            }
        }
        for finish in &op.finish {
            func.instruction(finish);
        }
        func.instruction(&Instruction::Else);
        let count = locals.len() as u32;
        self.emit_frame_begin(func, count);
        for (slot, &local) in locals.iter().enumerate() {
            self.emit_slot_addr(func, slot as u32);
            func.instruction(&Instruction::LocalGet(local));
            func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                offset: 0,
                align: 3,
                memory_index: 0,
            }));
        }
        self.emit_memcall(func, bridge, count);
        self.block_depth -= 1;
        func.instruction(&Instruction::End);
    }
}
