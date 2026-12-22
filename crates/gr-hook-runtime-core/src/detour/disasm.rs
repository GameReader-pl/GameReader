//! Decoding and relocating the instructions a hook steals from its target.
//!
//! Patching a 5-byte jump over a function entry overwrites whole instructions, so the original
//! bytes have to be re-emitted somewhere else before the patch goes in. That is not a memcpy:
//! relative branches and RIP-relative operands mean different things at a different address.
//! `iced-x86` does the decode and the re-encode, so this module never hand-rolls instruction
//! lengths or displacement fixups.

#[cfg(target_arch = "x86_64")]
use iced_x86::InstructionBlock;
use iced_x86::{BlockEncoder, BlockEncoderOptions, Decoder, DecoderOptions, Instruction};
#[cfg(target_arch = "x86")]
use iced_x86::{Code, InstructionBlock};

/// `jmp qword ptr [rip+0]` followed by the 8-byte destination.
///
/// Deliberately **not** `mov rax, imm64; jmp rax`. The trampoline jumps back into the middle of
/// the target function, where the untouched remainder of the prologue may still be using RAX —
/// the very common MSVC opening `mov rax, rsp; mov [rax+8], rbx; …` keeps the stack pointer
/// there and indexes off it for several more instructions. A register-clobbering jump would
/// corrupt those stores. The RIP-relative indirect form touches no register at all.
#[cfg(target_arch = "x86_64")]
pub(crate) const ABS_JUMP_LEN: usize = 14;

/// Write the register-preserving absolute jump described on [`ABS_JUMP_LEN`].
///
/// # Safety
/// `buffer` must be writable for [`ABS_JUMP_LEN`] bytes.
#[cfg(target_arch = "x86_64")]
pub(crate) unsafe fn write_abs_jump(buffer: *mut u8, destination: u64) {
    let mut stub = [0u8; ABS_JUMP_LEN];
    stub[0] = 0xFF;
    stub[1] = 0x25;
    stub[2..6].copy_from_slice(&0u32.to_le_bytes()); // rip-relative displacement of 0
    stub[6..14].copy_from_slice(&destination.to_le_bytes());
    unsafe { std::ptr::copy_nonoverlapping(stub.as_ptr(), buffer, stub.len()) };
}

/// Where each stolen instruction ended up, so a thread stopped inside the patched range can be
/// moved to the equivalent point in the trampoline.
#[derive(Debug, Clone)]
pub(crate) struct RelocationMapping {
    pub old_instruction_offsets: Vec<u32>,
    pub new_instruction_offsets: Vec<u32>,
}

fn bitness() -> u32 {
    #[cfg(target_arch = "x86")]
    {
        32
    }
    #[cfg(target_arch = "x86_64")]
    {
        64
    }
}

/// Total length of whole instructions at `address` covering at least `min_size` bytes.
///
/// A patch must never split an instruction, so this rounds up to the next boundary.
///
/// # Safety
/// `address` must be readable for `min_size + 15` bytes.
pub(crate) unsafe fn stolen_len(address: *const u8, min_size: usize) -> Result<usize, String> {
    // 15 bytes is the longest possible x86 instruction, so the last one always decodes whole.
    let read_len = min_size.saturating_add(15).max(15);
    let code = unsafe { std::slice::from_raw_parts(address, read_len) };
    let mut decoder = Decoder::with_ip(bitness(), code, address as u64, DecoderOptions::NONE);

    let mut total = 0usize;
    while decoder.can_decode() && total < min_size {
        let mut instruction = Instruction::default();
        decoder.decode_out(&mut instruction);
        if instruction.is_invalid() {
            return Err("invalid instruction while measuring the hook site".to_owned());
        }
        total += instruction.len();
        if total >= min_size {
            return Ok(total);
        }
    }

    Err("not enough decodable instructions at the hook site".to_owned())
}

/// Re-emit `len` bytes of instructions from `target` into `trampoline`, followed by a jump back
/// to `target + len`.
///
/// `capacity` is the size of the trampoline allocation; the encoded block plus the jump back
/// must fit inside it.
///
/// # Safety
/// `target` must be readable for `len` bytes and `trampoline` writable for `capacity` bytes.
pub(crate) unsafe fn relocate(
    target: *const u8,
    trampoline: *mut u8,
    capacity: usize,
    len: usize,
) -> Result<RelocationMapping, String> {
    let code = unsafe { std::slice::from_raw_parts(target, len) };
    let mut decoder = Decoder::with_ip(bitness(), code, target as u64, DecoderOptions::NONE);

    let mut instructions = Vec::new();
    let mut old_instruction_offsets: Vec<u32> = Vec::new();

    while decoder.can_decode() {
        let instr = decoder.decode();
        if instr.is_invalid() {
            return Err("invalid instruction while relocating the hook site".to_owned());
        }
        let offset = instr
            .ip()
            .checked_sub(target as u64)
            .and_then(|o| u32::try_from(o).ok())
            .ok_or_else(|| "relocated instruction offset out of range".to_owned())?;
        old_instruction_offsets.push(offset);
        instructions.push(instr);
    }

    let original_count = instructions.len();
    let return_addr = (target as u64).saturating_add(len as u64);

    // On x86 the jump back is a normal rel32 and can be encoded as part of the block. On x64 the
    // trampoline may live anywhere in the address space, so it is appended below as an absolute
    // jump instead.
    #[cfg(target_arch = "x86")]
    instructions.push(
        Instruction::with_branch(Code::Jmp_rel32_32, return_addr)
            .map_err(|_| "failed to build the jump back to the target".to_owned())?,
    );

    let block = InstructionBlock::new(&instructions, trampoline as u64);
    let encoded = BlockEncoder::encode(
        bitness(),
        block,
        BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS,
    )
    .map_err(|e| format!("could not re-encode the stolen instructions: {e}"))?;

    if encoded.new_instruction_offsets.len() < original_count {
        return Err("encoder returned fewer instruction offsets than instructions".to_owned());
    }

    #[cfg(target_arch = "x86_64")]
    let required = encoded.code_buffer.len().saturating_add(ABS_JUMP_LEN);
    #[cfg(target_arch = "x86")]
    let required = encoded.code_buffer.len();

    // The allocation is fixed-size and the encoded form can be longer than the original (a
    // relative branch may widen into an absolute one), so this has to be checked rather than
    // assumed — writing past the end would corrupt whatever the OS placed after the page.
    if required > capacity {
        return Err(format!(
            "relocated code needs {required} bytes but the trampoline holds {capacity}"
        ));
    }

    unsafe {
        std::ptr::copy_nonoverlapping(
            encoded.code_buffer.as_ptr(),
            trampoline,
            encoded.code_buffer.len(),
        );
    }

    #[cfg(target_arch = "x86_64")]
    unsafe {
        write_abs_jump(trampoline.add(encoded.code_buffer.len()), return_addr);
    }

    Ok(RelocationMapping {
        old_instruction_offsets,
        new_instruction_offsets: encoded.new_instruction_offsets[..original_count].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The opening of a typical MSVC x64 frame, and the exact shape that makes a
    /// register-clobbering jump-back unsafe: RAX stays live across the stolen bytes.
    #[cfg(target_arch = "x86_64")]
    const MSVC_PROLOGUE: &[u8] = &[
        0x48, 0x8B, 0xC4, // mov rax, rsp
        0x48, 0x89, 0x58, 0x08, // mov [rax+8], rbx
        0x48, 0x89, 0x68, 0x10, // mov [rax+10h], rbp
        0x57, // push rdi
        0xC3, // ret
    ];

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn stolen_length_rounds_up_to_an_instruction_boundary() {
        // 5 bytes of patch lands inside the 4-byte `mov [rax+8], rbx`, so the whole
        // instruction has to come along: 3 + 4 = 7.
        let len = unsafe { stolen_len(MSVC_PROLOGUE.as_ptr(), 5) }.expect("measure prologue");
        assert_eq!(len, 7);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn stolen_length_is_exact_when_it_already_aligns() {
        let len = unsafe { stolen_len(MSVC_PROLOGUE.as_ptr(), 3) }.expect("measure prologue");
        assert_eq!(len, 3);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn absolute_jump_preserves_every_register() {
        let mut buf = [0u8; ABS_JUMP_LEN];
        unsafe { write_abs_jump(buf.as_mut_ptr(), 0xDEAD_BEEF_CAFE_1234) };

        // FF 25 <rip+0> — an indirect jump through the following 8 bytes. Critically this is
        // not `48 B8` (`mov rax, imm64`), which would destroy a live RAX.
        assert_eq!(&buf[0..2], &[0xFF, 0x25]);
        assert_ne!(&buf[0..2], &[0x48, 0xB8]);
        assert_eq!(&buf[2..6], &0u32.to_le_bytes());
        assert_eq!(&buf[6..14], &0xDEAD_BEEF_CAFE_1234u64.to_le_bytes());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn relocation_refuses_to_overrun_the_trampoline() {
        let len = unsafe { stolen_len(MSVC_PROLOGUE.as_ptr(), 5) }.expect("measure");
        let mut tiny = [0u8; 8];
        let err = unsafe { relocate(MSVC_PROLOGUE.as_ptr(), tiny.as_mut_ptr(), tiny.len(), len) }
            .expect_err("must reject a trampoline that cannot hold the jump back");
        assert!(err.contains("trampoline holds"), "{err}");
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn relocation_emits_the_stolen_bytes_and_a_jump_back() {
        let len = unsafe { stolen_len(MSVC_PROLOGUE.as_ptr(), 5) }.expect("measure");
        let mut buf = [0u8; 128];
        let map = unsafe { relocate(MSVC_PROLOGUE.as_ptr(), buf.as_mut_ptr(), buf.len(), len) }
            .expect("relocate prologue");

        assert_eq!(map.old_instruction_offsets, vec![0, 3]);
        assert_eq!(map.new_instruction_offsets.len(), 2);
        // These instructions are position-independent, so they re-encode byte-identically.
        assert_eq!(&buf[..len], &MSVC_PROLOGUE[..len]);
        // …followed by the absolute jump back to target + len.
        assert_eq!(&buf[len..len + 2], &[0xFF, 0x25]);
        let dest = u64::from_le_bytes(buf[len + 6..len + 14].try_into().expect("8 bytes"));
        assert_eq!(dest, MSVC_PROLOGUE.as_ptr() as u64 + len as u64);
    }

    #[test]
    fn undecodable_bytes_are_reported_not_guessed() {
        let garbage = [0xFFu8; 32];
        assert!(unsafe { stolen_len(garbage.as_ptr(), 5) }.is_err());
    }
}
