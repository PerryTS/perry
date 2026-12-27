//! `crc32c`: the instruction of the processor, 8 bytes at a time, or a table
//! where the processor the program is compiled for has none. Every x86-64
//! processor from `x86-64-v2` on has it, and every 64-bit ARM one from
//! ARMv8.1 on.

use std::fmt::Write;

/// The names of the instruction for 8, 4, 2 and 1 bytes. x86-64 keeps the CRC
/// of the first one in 64 bits.
struct Names {
    names: [&'static str; 4],
    is_x64: bool,
}

const X64: Names = Names {
    names: [
        "llvm.x86.sse42.crc32.64.64",
        "llvm.x86.sse42.crc32.32.32",
        "llvm.x86.sse42.crc32.32.16",
        "llvm.x86.sse42.crc32.32.8",
    ],
    is_x64: true,
};

const ARM64: Names = Names {
    names: [
        "llvm.aarch64.crc32cx",
        "llvm.aarch64.crc32cw",
        "llvm.aarch64.crc32ch",
        "llvm.aarch64.crc32cb",
    ],
    is_x64: false,
};

/// The CRC `out` of the CRC `crc` and the `bytes` at `at`.
fn step(ir: &mut String, target: &Names, bytes: u32, at: &str, crc: &str, out: &str) {
    let name = target.names[3 - bytes.ilog2() as usize];
    let ty = format!("i{}", bytes * 8);
    let _ = writeln!(ir, "  {out}.data = load {ty}, ptr {at}, align 1, !tbaa !4");
    if target.is_x64 && bytes == 8 {
        let _ = write!(
            ir,
            "  {out}.wide = zext i32 {crc} to i64\n  \
             {out}.next = call i64 @{name}(i64 {out}.wide, i64 {out}.data)\n  \
             {out} = trunc i64 {out}.next to i32\n"
        );
    } else if target.is_x64 || bytes >= 4 {
        let _ = writeln!(ir, "  {out} = call i32 @{name}(i32 {crc}, {ty} {out}.data)");
    } else {
        // ARM takes a small value in 32 bits.
        let _ = write!(
            ir,
            "  {out}.small = zext {ty} {out}.data to i32\n  \
             {out} = call i32 @{name}(i32 {crc}, i32 {out}.small)\n"
        );
    }
}

/// `perry.crc32c(crc, bytes, from, to)`. The CRC is inverted before and after,
/// so that two calls in a row give the CRC of both ranges.
pub(super) fn emit(triple: &str, has_instruction: bool, ir: &mut String) {
    ir.push_str(
        "\ndefine internal i32 @perry.crc32c(i32 %crc, ptr %bytes, i64 %from, i64 %to) #0 {\n\
         entry:\n  \
         %start = xor i32 %crc, -1\n  \
         %first = getelementptr i8, ptr %bytes, i64 %from\n  \
         %count = sub i64 %to, %from\n",
    );
    if !has_instruction {
        emit_table(ir);
        return;
    }
    let target = match triple.starts_with("x86_64") {
        true => X64,
        false => ARM64,
    };
    ir.push_str(
        "  %whole = and i64 %count, -8\n  \
         %has_words = icmp sgt i64 %whole, 0\n  \
         br i1 %has_words, label %words, label %rest\n\
         words:\n  \
         %i = phi i64 [ 0, %entry ], [ %i.next, %words ]\n  \
         %c = phi i32 [ %start, %entry ], [ %c.next, %words ]\n  \
         %word = getelementptr i8, ptr %first, i64 %i\n",
    );
    step(ir, &target, 8, "%word", "%c", "%c.next");
    ir.push_str(
        "  %i.next = add nuw nsw i64 %i, 8\n  \
         %more = icmp ne i64 %i.next, %whole\n  \
         br i1 %more, label %words, label %rest\n\
         rest:\n  \
         %crc.0 = phi i32 [ %start, %entry ], [ %c.next, %words ]\n  \
         %at.0 = getelementptr i8, ptr %first, i64 %whole\n  \
         br label %test.4\n",
    );
    // The last 7 bytes at most: 4, 2 and 1 of them, as the count has the bit.
    for (index, bytes) in [4u32, 2, 1].into_iter().enumerate() {
        let next = index + 1;
        let after = match bytes {
            1 => "done".to_string(),
            _ => format!("test.{}", bytes / 2),
        };
        let _ = write!(
            ir,
            "test.{bytes}:\n  \
             %bit.{bytes} = and i64 %count, {bytes}\n  \
             %has.{bytes} = icmp ne i64 %bit.{bytes}, 0\n  \
             br i1 %has.{bytes}, label %take.{bytes}, label %end.{bytes}\n\
             take.{bytes}:\n"
        );
        step(
            ir,
            &target,
            bytes,
            &format!("%at.{index}"),
            &format!("%crc.{index}"),
            &format!("%crc.taken.{bytes}"),
        );
        let _ = write!(
            ir,
            "  br label %end.{bytes}\n\
             end.{bytes}:\n  \
             %crc.{next} = phi i32 [ %crc.{index}, %test.{bytes} ], [ %crc.taken.{bytes}, %take.{bytes} ]\n  \
             %at.{next} = getelementptr i8, ptr %at.{index}, i64 %bit.{bytes}\n  \
             br label %{after}\n"
        );
    }
    ir.push_str("done:\n  %result = xor i32 %crc.3, -1\n  ret i32 %result\n}\n");
    let [eight, four, two, one] = target.names;
    let _ = match target.is_x64 {
        true => write!(
            ir,
            "declare i64 @{eight}(i64, i64)\ndeclare i32 @{four}(i32, i32)\n\
             declare i32 @{two}(i32, i16)\ndeclare i32 @{one}(i32, i8)\n"
        ),
        false => write!(
            ir,
            "declare i32 @{eight}(i32, i64)\ndeclare i32 @{four}(i32, i32)\n\
             declare i32 @{two}(i32, i32)\ndeclare i32 @{one}(i32, i32)\n"
        ),
    };
}

/// One byte at a time, with what each of the 256 bytes adds.
fn emit_table(ir: &mut String) {
    ir.push_str(
        "  %has_bytes = icmp sgt i64 %count, 0\n  \
         br i1 %has_bytes, label %next, label %done\n\
         next:\n  \
         %i = phi i64 [ 0, %entry ], [ %i.next, %next ]\n  \
         %c = phi i32 [ %start, %entry ], [ %c.next, %next ]\n  \
         %at = getelementptr i8, ptr %first, i64 %i\n  \
         %byte = load i8, ptr %at, align 1, !tbaa !4\n  \
         %low = trunc i32 %c to i8\n  \
         %index = xor i8 %low, %byte\n  \
         %wide = zext i8 %index to i64\n  \
         %entry_at = getelementptr inbounds i32, ptr @perry.crc32c_table, i64 %wide\n  \
         %added = load i32, ptr %entry_at, align 4\n  \
         %high = lshr i32 %c, 8\n  \
         %c.next = xor i32 %high, %added\n  \
         %i.next = add nuw nsw i64 %i, 1\n  \
         %more = icmp slt i64 %i.next, %count\n  \
         br i1 %more, label %next, label %done\n\
         done:\n  \
         %last = phi i32 [ %start, %entry ], [ %c.next, %next ]\n  \
         %result = xor i32 %last, -1\n  \
         ret i32 %result\n}\n",
    );
    let added = |byte: u32| {
        (0..8).fold(byte, |crc, _| match crc & 1 {
            1 => (crc >> 1) ^ 0x82f6_3b78,
            _ => crc >> 1,
        })
    };
    let table: Vec<String> = (0..256)
        .map(|byte| format!("i32 {}", added(byte)))
        .collect();
    let _ = writeln!(
        ir,
        "@perry.crc32c_table = internal unnamed_addr constant [256 x i32] [{}]",
        table.join(", ")
    );
}

#[cfg(test)]
#[path = "checksum_tests.rs"]
mod tests;
