//! Copies between our memory and the title's that fail instead of faulting.
//!
//! Title memory may be unmapped, remapped or made read-only by the title's
//! other threads while we copy it, so copies went through the kernel
//! (`ReadProcessMemory`, `NtWriteVirtualMemory`), which reports a missing
//! page instead of faulting: some 35,000 calls a frame, each of which locks
//! the pages it copies, 39 ms of kernel time on the submitting thread alone.
//!
//! [`copy`] is one `rep movsb`. A fault in it is taken by the handler of
//! [`crate::watch`] (`on_write`, the first in the process), which opens a
//! block we guard ourselves and lets the copy go on, and otherwise sends it
//! to its failing exit. `VICTORY_SAFE_COPY=0`: through the kernel, as before.

use std::sync::OnceLock;

std::arch::global_asm!(
    ".globl victory_safe_copy",
    ".globl victory_safe_copy_at",
    ".globl victory_safe_copy_after",
    ".globl victory_safe_copy_failed",
    // rcx destination, rdx source, r8 bytes; eax: whether all were copied.
    // A leaf that leaves the stack alone (the two registers it must give
    // back are kept in volatile ones), so a stack walk through it works.
    "victory_safe_copy:",
    "mov r10, rsi",
    "mov r11, rdi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "victory_safe_copy_at:",
    "rep movsb",
    "victory_safe_copy_after:",
    "mov eax, 1",
    "mov rsi, r10",
    "mov rdi, r11",
    "ret",
    "victory_safe_copy_failed:",
    "xor eax, eax",
    "mov rsi, r10",
    "mov rdi, r11",
    "ret",
    ".globl victory_safe_put",
    ".globl victory_safe_put_at",
    ".globl victory_safe_put_after",
    ".globl victory_safe_put_failed",
    // Store the selected bytes (ymm1) of the captured block (ymm0) at rcx.
    // A full block or a set of whole dwords still takes one vector store.
    // A mixed dword is published in one aligned store as before. Store a
    // single byte or halfword directly. For any other mask, compare/exchange
    // against the live dword so a concurrent title write to its other bytes
    // survives. The caller's 32 bytes of Win64 shadow space hold the captured
    // card data. r9, r10 and r11 stay valid at every possible fault exit.
    // All eight counters changed their low byte or low halfword. Extract one
    // value per dword; each store is naturally aligned and touches that value only.
    ".macro victory_store_low extract, width, step",
    "vextracti128 xmm2, ymm0, 1",
    "\\extract \\width ptr [rcx],      xmm0, 0",
    "\\extract \\width ptr [rcx + 4],  xmm0, \\step",
    "\\extract \\width ptr [rcx + 8],  xmm0, 2 * \\step",
    "\\extract \\width ptr [rcx + 12], xmm0, 3 * \\step",
    "\\extract \\width ptr [rcx + 16], xmm2, 0",
    "\\extract \\width ptr [rcx + 20], xmm2, \\step",
    "\\extract \\width ptr [rcx + 24], xmm2, 2 * \\step",
    "\\extract \\width ptr [rcx + 28], xmm2, 3 * \\step",
    ".endm",
    // Publish a pair of mixed words together. xmm2 contains the bits to
    // preserve; the selected card bytes are in the captured block on the stack.
    ".macro victory_store_pair offset, lane",
    "vpextrq rdx, xmm2, \\lane",
    "mov rax, qword ptr [rcx + \\offset]",
    "78:",
    "mov r8, rax",
    "and r8, rdx",
    "or r8, qword ptr [rsp + 8 + \\offset]",
    "lock cmpxchg qword ptr [rcx + \\offset], r8",
    "jne 78b",
    ".endm",
    ".macro victory_store_selected",
    "vpmovmskb eax, ymm1",
    "test eax, eax",
    "jz 94f",
    "cmp eax, -1",
    "jne 90f",
    "vmovdqu ymmword ptr [rcx], ymm0",
    "jmp 94f",
    "90:",
    "cmp eax, 0x11111111",
    "je 87f",
    "cmp eax, 0x33333333",
    "je 88f",
    "vpcmpeqd ymm2, ymm1, ymm5",
    "vptest ymm2, ymm2",
    "jz 89f",
    "vpmaskmovd ymmword ptr [rcx], ymm2, ymm0",
    "vpandn ymm2, ymm2, ymm1",
    "vpmovmskb eax, ymm2",
    "test eax, eax",
    "jz 94f",
    "jmp 92f",
    "89:",
    // All mixed, with something to store in each of the eight dwords and at
    // least two bytes per word on average: four aligned qword CAS operations
    // cover the block. An unaligned or partly padded block takes the word path.
    "vpxor ymm2, ymm2, ymm2",
    "vpcmpeqd ymm2, ymm1, ymm2",
    "vptest ymm2, ymm2",
    "jnz 92f",
    "test cl, 7",
    "jnz 92f",
    "vmovq xmm3, rdx",
    "popcnt edx, eax",
    "cmp edx, 16",
    "vmovq rdx, xmm3",
    "jb 92f",
    "vmovq xmm4, r8",
    "vpand ymm2, ymm1, ymm0",
    "vmovdqu ymmword ptr [rsp + 8], ymm2",
    "vpxor ymm2, ymm1, ymm5",
    "victory_store_pair 0, 0",
    "victory_store_pair 8, 1",
    "vextracti128 xmm2, ymm2, 1",
    "victory_store_pair 16, 0",
    "victory_store_pair 24, 1",
    "vmovq rdx, xmm3",
    "vmovq r8, xmm4",
    "jmp 94f",
    "92:",
    "vmovdqu ymmword ptr [rsp + 8], ymm0",
    "vmovq xmm3, rcx",
    "vpinsrq xmm3, xmm3, rdx, 1",
    "vmovq xmm4, r8",
    "93:",
    // The first remaining dword: ecx its byte offset, edx its four mask bits.
    "bsf ecx, eax",
    "and ecx, 28",
    "mov edx, eax",
    "shr edx, cl",
    "and edx, 15",
    "mov r8d, edx",
    "shl r8d, cl",
    "xor eax, r8d",
    "vmovd xmm2, eax",
    "vmovq r8, xmm3",
    "add r8, rcx",
    "mov eax, dword ptr [rsp + rcx + 8]",
    "cmp edx, 1",
    "je 81f",
    "cmp edx, 3",
    "je 82f",
    "cmp edx, 12",
    "je 83f",
    "lea ecx, [rdx - 1]",
    "test ecx, edx",
    "jnz 84f",
    "bsf ecx, edx",
    "add r8, rcx",
    "shl ecx, 3",
    "shr eax, cl",
    "81:",
    "mov byte ptr [r8], al",
    "jmp 86f",
    "83:",
    "shr eax, 16",
    "add r8, 2",
    "82:",
    "mov word ptr [r8], ax",
    "jmp 86f",
    "84:",
    "lea rcx, [rip + victory_dword_masks]",
    "mov edx, dword ptr [rcx + rdx * 4]",
    "and eax, edx",
    // Dwords are processed in order; the first captured dword is free now.
    "mov dword ptr [rsp + 8], eax",
    "not edx",
    "mov eax, dword ptr [r8]",
    "85:",
    "mov ecx, eax",
    "and ecx, edx",
    "or ecx, dword ptr [rsp + 8]",
    "lock cmpxchg dword ptr [r8], ecx",
    "jne 85b",
    "86:",
    "vmovd eax, xmm2",
    "test eax, eax",
    "jnz 93b",
    "vmovq rcx, xmm3",
    "vpextrq rdx, xmm3, 1",
    "vmovq r8, xmm4",
    "jmp 94f",
    "87:",
    "victory_store_low vpextrb, byte, 4",
    "jmp 94f",
    "88:",
    "victory_store_low vpextrw, word, 2",
    "94:",
    ".endm",
    // rcx destination, rdx what was there, r8 what is to be there, r9 blocks
    // of 32 bytes. eax: whether every changed byte could be stored.
    "victory_safe_put:",
    "test r9, r9",
    "jz 4f",
    "vpcmpeqd ymm5, ymm5, ymm5",
    "2:",
    "vmovdqu ymm0, ymmword ptr [r8]",
    "vpcmpeqb ymm1, ymm0, ymmword ptr [rdx]",
    "vpxor ymm1, ymm1, ymm5",
    "victory_safe_put_at:",
    "victory_store_selected",
    "victory_safe_put_after:",
    "add rcx, 32",
    "add rdx, 32",
    "add r8, 32",
    "dec r9",
    "jnz 2b",
    "vzeroupper",
    "4:",
    "mov eax, 1",
    "ret",
    "victory_safe_put_failed:",
    "vzeroupper",
    "xor eax, eax",
    "ret",
    ".globl victory_safe_merge",
    ".globl victory_safe_merge_at",
    ".globl victory_safe_merge_after",
    ".globl victory_safe_merge_failed",
    // rcx title memory, rdx what the card holds, r8 what it held when last
    // looked at, r9 blocks of 32 bytes, fifth where the two counts go. Where
    // a byte of the second differs from the third, it goes into the third
    // and, if needed, title memory. rax: the blocks left when a title page
    // could not be read or written (0: all done). Counts: changed blocks,
    // dwords in which we stored at least one byte.
    "victory_safe_merge:",
    "xor r10d, r10d",
    "xor r11d, r11d",
    "test r9, r9",
    "jz 6f",
    "vpcmpeqd ymm5, ymm5, ymm5",
    "2:",
    "vmovdqu ymm0, ymmword ptr [rdx]",
    "vpcmpeqb ymm1, ymm0, ymmword ptr [r8]",
    "vpmovmskb eax, ymm1",
    "cmp eax, -1",
    "je 5f",
    "victory_safe_merge_at:",
    "vmovdqu ymm2, ymmword ptr [rcx]",
    "vpcmpeqb ymm2, ymm0, ymm2",
    "vpor ymm1, ymm1, ymm2",
    "vpxor ymm1, ymm1, ymm5",
    "victory_store_selected",
    "victory_safe_merge_after:",
    "vpxor ymm2, ymm2, ymm2",
    "vpcmpeqd ymm2, ymm1, ymm2",
    "vmovmskps eax, ymm2",
    "xor eax, 255",
    "popcnt eax, eax",
    "add r11, rax",
    "inc r10",
    "vmovdqu ymmword ptr [r8], ymm0",
    "5:",
    "add rcx, 32",
    "add rdx, 32",
    "add r8, 32",
    "dec r9",
    "jnz 2b",
    "6:",
    "victory_safe_merge_failed:",
    "vzeroupper",
    "mov rax, qword ptr [rsp + 40]",
    "mov qword ptr [rax], r10",
    "mov qword ptr [rax + 8], r11",
    "mov rax, r9",
    "ret",
    // Expanded masks for the mixed-dword compare/exchange, indexed by four bits.
    ".p2align 4",
    "victory_dword_masks:",
    ".long 0, 0xff, 0xff00, 0xffff, 0xff0000, 0xff00ff, 0xffff00, 0xffffff",
    ".long 0xff000000, 0xff0000ff, 0xff00ff00, 0xff00ffff, 0xffff0000, 0xffff00ff, 0xffffff00, 0xffffffff",
);

// [`copy`] of less than [`WIDE_BELOW`] bytes: 32 bytes at a time through the
// processor's 256-bit registers, and the last bytes one by one. Measured on a
// Ryzen 7 9800X3D with the source just written by another core
// (`mi-pc/banco-copia`): single pages of 4 KiB at 34.7 GB/s against 15.8 with
// `rep movsb`, 2 KiB at 27.1 against 16.5, 480 bytes at 15.7 against 11.8;
// from 8 KiB on `rep movsb` is as fast or faster (50.8 against 47.7 GB/s).
// Every instruction that touches memory lies between the two labels, as the
// one above does: a fault in any of them leaves through the failing exit.
std::arch::global_asm!(
    ".globl victory_safe_copy_wide",
    ".globl victory_safe_copy_wide_at",
    ".globl victory_safe_copy_wide_after",
    ".globl victory_safe_copy_wide_failed",
    // rcx destination, rdx source, r8 bytes; eax: whether all were copied.
    // A leaf that leaves the stack alone, as `victory_safe_copy`; ymm0 to
    // ymm3 are the caller's to lose.
    "victory_safe_copy_wide:",
    "mov r10, rsi",
    "mov r11, rdi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "victory_safe_copy_wide_at:",
    "cmp rcx, 128",
    "jb 3f",
    "2:",
    "vmovdqu ymm0, ymmword ptr [rsi]",
    "vmovdqu ymm1, ymmword ptr [rsi + 32]",
    "vmovdqu ymm2, ymmword ptr [rsi + 64]",
    "vmovdqu ymm3, ymmword ptr [rsi + 96]",
    "vmovdqu ymmword ptr [rdi], ymm0",
    "vmovdqu ymmword ptr [rdi + 32], ymm1",
    "vmovdqu ymmword ptr [rdi + 64], ymm2",
    "vmovdqu ymmword ptr [rdi + 96], ymm3",
    "add rsi, 128",
    "add rdi, 128",
    "sub rcx, 128",
    "cmp rcx, 128",
    "jae 2b",
    "3:",
    "cmp rcx, 32",
    "jb 5f",
    "4:",
    "vmovdqu ymm0, ymmword ptr [rsi]",
    "vmovdqu ymmword ptr [rdi], ymm0",
    "add rsi, 32",
    "add rdi, 32",
    "sub rcx, 32",
    "cmp rcx, 32",
    "jae 4b",
    "5:",
    "rep movsb",
    "victory_safe_copy_wide_after:",
    "vzeroupper",
    "mov eax, 1",
    "mov rsi, r10",
    "mov rdi, r11",
    "ret",
    "victory_safe_copy_wide_failed:",
    "vzeroupper",
    "xor eax, eax",
    "mov rsi, r10",
    "mov rdi, r11",
    "ret",
);

/// Copies shorter than this go 32 bytes at a time (`victory_safe_copy_wide`).
const WIDE_BELOW: usize = 8192;

unsafe extern "system" {
    fn victory_safe_copy(dst: *mut u8, src: *const u8, len: usize) -> u32;
    fn victory_safe_copy_wide(dst: *mut u8, src: *const u8, len: usize) -> u32;
    fn victory_safe_copy_wide_at();
    fn victory_safe_copy_wide_after();
    fn victory_safe_copy_wide_failed();
    fn victory_safe_copy_at();
    fn victory_safe_copy_after();
    fn victory_safe_copy_failed();
    fn victory_safe_put(dst: *mut u8, was: *const u8, now: *const u8, blocks: usize) -> u32;
    fn victory_safe_put_at();
    fn victory_safe_put_after();
    fn victory_safe_put_failed();
    fn victory_safe_merge(title: *mut u8, now: *const u8, held: *mut u8, blocks: usize, counts: *mut [u64; 2]) -> usize;
    fn victory_safe_merge_at();
    fn victory_safe_merge_after();
    fn victory_safe_merge_failed();
}

/// What [`merge`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Merged {
    /// Blocks of 32 bytes in which the card's bytes were new.
    pub(crate) new: u64,
    /// Dwords in which at least one byte was stored (one unit per unaligned end byte).
    pub(crate) dwords: u64,
    /// Whether title memory could be read and written wherever it had to be.
    pub(crate) there: bool,
}

/// What shaders wrote goes into title memory: every byte of `now` that
/// differs from the one in `held` goes to `title` and into `held`, every
/// other byte of both stays as it is, including a title store into an
/// adjacent byte after the merge reads title memory.
///
/// Where title memory cannot be read or written, the rest of `held` takes
/// `now` if `take` says so (the caller has the card's bytes nowhere else),
/// else it stays.
///
/// # Safety
/// `now` and `held` are `len` bytes of ours, not overlapping, that nothing
/// else writes (but for `now` the card: it is read once); `title` is as
/// [`copy`]'s. The stretch lies in one page of 4 KiB of title memory. [`on`]
/// must have been asked.
pub(crate) unsafe fn merge(title: *mut u8, now: *const u8, held: *mut u8, len: usize, take: bool) -> Merged {
    let mut out = Merged { there: true, ..Merged::default() };
    let mut at = 0;
    while at < len {
        let address = title.addr() + at;
        let left = len - at;
        if !address.is_multiple_of(4) || left < 4 {
            // A dword only partly in the stretch: its bytes one by one.
            // SAFETY: inside the stretch.
            unsafe {
                let byte = now.add(at).read_volatile();
                let mut there = 0u8;
                if byte != held.add(at).read() {
                    out.new += 1;
                    let mut ok = copy(&mut there, title.add(at), 1);
                    if ok && there != byte {
                        ok = copy(title.add(at), &byte, 1);
                        out.dwords += u64::from(ok);
                    }
                    out.there &= ok;
                    if ok || take {
                        held.add(at).write(byte);
                    }
                }
            }
            at += 1;
            continue;
        }
        let into = address % 32;
        let mut counts = [0u64; 2];
        if into != 0 || left < 32 {
            // Part of a block: in a block of its own, equal beside the part.
            let n = (32 - into).min(left) & !3;
            let (mut new, mut old) = ([0u8; 32], [0u8; 32]);
            // SAFETY: inside the stretch; the block of title memory around
            // it lies in the same page, and nothing of it outside the part
            // is stored (the two arrays are equal there).
            unsafe {
                std::ptr::copy_nonoverlapping(now.add(at), new.as_mut_ptr().add(into), n);
                std::ptr::copy_nonoverlapping(held.add(at), old.as_mut_ptr().add(into), n);
                let stuck = victory_safe_merge(title.wrapping_add(at).wrapping_sub(into), new.as_ptr(), old.as_mut_ptr(), 1, &mut counts);
                out.there &= stuck == 0;
                let from = if stuck != 0 && take { new.as_ptr() } else { old.as_ptr() };
                std::ptr::copy_nonoverlapping(from.add(into), held.add(at), n);
            }
            at += n;
        } else {
            let blocks = left / 32;
            // SAFETY: whole blocks of the stretch.
            let stuck = unsafe { victory_safe_merge(title.add(at), now.add(at), held.add(at), blocks, &mut counts) };
            if stuck != 0 {
                out.there = false;
                if take {
                    let from = at + (blocks - stuck) * 32;
                    // SAFETY: the blocks that were not done.
                    unsafe { std::ptr::copy_nonoverlapping(now.add(from), held.add(from), stuck * 32) };
                }
            }
            at += blocks * 32;
        }
        out.new += counts[0];
        out.dwords += counts[1];
    }
    out
}

/// Whether the `len` bytes at `a` and `b` differ.
///
/// # Safety
/// Both are `len` bytes that can be read; the card may be writing them.
pub(crate) unsafe fn differ(a: *const u8, b: *const u8, len: usize) -> bool {
    use std::arch::x86_64::{__m256i, _mm256_loadu_si256, _mm256_or_si256, _mm256_setzero_si256, _mm256_testz_si256, _mm256_xor_si256};
    /// # Safety
    /// [`differ`]'s; the processor has AVX2 (as the code above assumes).
    #[target_feature(enable = "avx2")]
    unsafe fn blocks(a: *const u8, b: *const u8, n: usize) -> bool {
        let mut at = 0;
        while at < n {
            let mut any = _mm256_setzero_si256();
            for k in at..n.min(at + 4) {
                // SAFETY: block `k`, inside both.
                let (x, y) = unsafe {
                    (_mm256_loadu_si256(a.add(k * 32).cast::<__m256i>()), _mm256_loadu_si256(b.add(k * 32).cast::<__m256i>()))
                };
                any = _mm256_or_si256(any, _mm256_xor_si256(x, y));
            }
            if _mm256_testz_si256(any, any) == 0 {
                return true;
            }
            at += 4;
        }
        false
    }
    // SAFETY: the caller's.
    if unsafe { blocks(a, b, len / 32) } {
        return true;
    }
    // SAFETY: the bytes behind the blocks.
    (len / 32 * 32..len).any(|i| unsafe { a.add(i).read_volatile() != b.add(i).read_volatile() })
}

/// Puts `now` at `dst` only where it differs from `was`. Other threads may
/// be writing the unchanged bytes, including adjacent bytes in one dword.
/// False if a page could not be written; then some may have been.
///
/// # Safety
/// As [`copy`]'s.
pub(crate) unsafe fn put_changed(dst: *mut u8, was: &[u8], now: &[u8]) -> bool {
    assert_eq!(was.len(), now.len());
    let n = now.len();
    let head = dst.addr().wrapping_neg() & 3;
    let head = head.min(n);
    let blocks = (n - head) / 32;
    let tail = head + blocks * 32;
    let end_words = tail + (n - tail) / 4 * 4;
    let mut all = true;
    if blocks > 0 {
        // SAFETY: the two slices hold the blocks; the destination's faults
        // leave through the failing exit.
        all &= unsafe { victory_safe_put(dst.add(head), was[head..].as_ptr(), now[head..].as_ptr(), blocks) != 0 };
    }
    if tail < end_words {
        // The last one to seven whole dwords use the same atomic stores as
        // the full blocks. Padded lanes are equal and never access dst.
        let (mut old, mut new) = ([0u8; 32], [0u8; 32]);
        old[..end_words - tail].copy_from_slice(&was[tail..end_words]);
        new[..end_words - tail].copy_from_slice(&now[tail..end_words]);
        // SAFETY: every selected dword is within the destination.
        all &= unsafe { victory_safe_put(dst.add(tail), old.as_ptr(), new.as_ptr(), 1) != 0 };
    }
    let single = |from: usize, to: usize| {
        let mut all = true;
        let mut i = from;
        while i < to {
            if was[i] == now[i] {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < to && was[i] != now[i] {
                i += 1;
            }
            // SAFETY: this entire run differs and lies inside the stretch.
            all &= unsafe { copy(dst.add(start), now[start..i].as_ptr(), i - start) };
        }
        all
    };
    all &= single(0, head);
    all &= single(end_words, n);
    all
}

/// Whether copies are made here and not by the kernel.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_SAFE_COPY").is_none_or(|v| v != "0");
        if on {
            crate::watch::install();
        }
        on
    })
}

/// Copies `len` bytes. False if a page of the source cannot be read or one
/// of the destination cannot be written; then some of the bytes may have
/// been copied.
///
/// # Safety
/// Of the two ranges, what is not title memory must be valid, and no Rust
/// reference may cover the destination. [`on`] must have been asked.
pub(crate) unsafe fn copy(dst: *mut u8, src: *const u8, len: usize) -> bool {
    // Short copies 32 bytes at a time (`VICTORY_COPY_WIDE=0`: every copy is
    // one `rep movsb`, as before): most of a frame's copies are single pages
    // and constants, which that instruction starts slowly on.
    if len < WIDE_BELOW && crate::toggled!("VICTORY_COPY_WIDE") {
        // SAFETY: as below.
        return unsafe { victory_safe_copy_wide(dst, src, len) != 0 };
    }
    // SAFETY: a fault on either side leaves through the failing exit
    // ([`failing_exit`]); the rest is the caller's.
    unsafe { victory_safe_copy(dst, src, len) != 0 }
}

/// For the fault handler: where a fault at instruction `at` is to go on, if
/// it is [`copy`]'s.
pub(crate) fn failing_exit(at: usize) -> Option<usize> {
    let (from, to) = (victory_safe_copy_at as *const () as usize, victory_safe_copy_after as *const () as usize);
    if (from..to).contains(&at) {
        return Some(victory_safe_copy_failed as *const () as usize);
    }
    let (from, to) = (victory_safe_copy_wide_at as *const () as usize, victory_safe_copy_wide_after as *const () as usize);
    if (from..to).contains(&at) {
        return Some(victory_safe_copy_wide_failed as *const () as usize);
    }
    let (from, to) = (victory_safe_put_at as *const () as usize, victory_safe_put_after as *const () as usize);
    if (from..to).contains(&at) {
        return Some(victory_safe_put_failed as *const () as usize);
    }
    let (from, to) = (victory_safe_merge_at as *const () as usize, victory_safe_merge_after as *const () as usize);
    (from..to).contains(&at).then_some(victory_safe_merge_failed as *const () as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc,
        VirtualFree, VirtualProtect,
    };

    struct Pages(*mut u8, usize);

    impl Pages {
        fn new(len: usize) -> Pages {
            // SAFETY: plain allocation.
            let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
            assert!(!at.is_null());
            Pages(at.cast(), len)
        }
        fn fill(&self) {
            for i in 0..self.1 {
                // SAFETY: inside the allocation.
                unsafe { self.0.add(i).write((i * 31 + 7) as u8) };
            }
        }
    }

    impl Drop for Pages {
        fn drop(&mut self) {
            // SAFETY: our allocation.
            unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn copies_every_length_and_alignment() {
        assert!(on());
        let (a, b) = (Pages::new(1 << 16), Pages::new(1 << 16));
        a.fill();
        for len in [0usize, 1, 3, 4, 8, 31, 64, 255, 4095, 4096, 4097, 60_000] {
            for (da, sa) in [(0usize, 0usize), (1, 0), (0, 3), (5, 2)] {
                // SAFETY: inside the two allocations.
                unsafe {
                    std::ptr::write_bytes(b.0, 0xEE, b.1);
                    assert!(copy(b.0.add(da), a.0.add(sa), len));
                    let (to, from) = (std::slice::from_raw_parts(b.0, b.1), std::slice::from_raw_parts(a.0, a.1));
                    assert_eq!(to[da..da + len], from[sa..sa + len]);
                    assert!(to[..da].iter().chain(&to[da + len..]).all(|&x| x == 0xEE));
                }
            }
        }
    }

    /// Only changed bytes are stored, at every alignment and length, even
    /// when the title has written all the other bytes since the snapshot.
    #[test]
    fn only_changed_bytes_are_put() {
        assert!(on());
        let pages = Pages::new(3 << 12);
        for at in [0usize, 1, 2, 3, 4, 13, 4090] {
            for len in [0usize, 1, 3, 4, 5, 31, 32, 33, 64, 100, 1000, 4096] {
                let was: Vec<u8> = (0..len).map(|i| (i * 13 + 1) as u8).collect();
                for step in [1usize, 5, 17, 64, 10_000] {
                    let mut now = was.clone();
                    for i in (0..len).step_by(step) {
                        now[i] ^= 0x5A;
                    }
                    // Other threads changed everything meanwhile.
                    // SAFETY: inside the allocation.
                    unsafe {
                        std::ptr::write_bytes(pages.0, 0xC3, pages.1);
                        assert!(put_changed(pages.0.add(at), &was, &now));
                        let there = std::slice::from_raw_parts(pages.0, pages.1);
                        for (k, &byte) in there.iter().enumerate() {
                            let expect = if (at..at + len).contains(&k) && was[k - at] != now[k - at] {
                                now[k - at]
                            } else {
                                0xC3
                            };
                            if byte != expect {
                                panic!("at {at} len {len} step {step} byte {k}: {byte:#x}, not {expect:#x}");
                            }
                            if k > at + len + 64 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        // SAFETY: pages of our allocation.
        unsafe {
            VirtualFree(pages.0.add(4096).cast(), 4096, MEM_DECOMMIT);
            let (was, now) = (vec![0u8; 8192], vec![1u8; 8192]);
            assert!(!put_changed(pages.0, &was, &now));
            // Nothing differs on the page that is not there: nothing fails.
            let mut now = was.clone();
            now[0] = 1;
            assert!(put_changed(pages.0, &was, &now));
        }
    }

    /// [`merge`] against what it is to do, byte by byte, for every kind of
    /// start, end and change: the bytes the card changed arrive in title
    /// memory and in what it held, no dword without one is stored.
    #[test]
    fn a_merge_puts_what_the_card_changed_and_nothing_else() {
        assert!(on());
        let pages = Pages::new(1 << 12);
        let mut seed = 1u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for round in 0..4000u32 {
            let at = random() as usize % 100;
            let len = random() as usize % 300;
            let (from, to) = (at, (at + len).min(400));
            let n = to - from;
            let base: Vec<u8> = (0..512).map(|_| random() as u8).collect();
            let was: Vec<u8> = base[from..to].to_vec();
            let mut held = was.clone();
            let mut now = was.clone();
            let mut title = base.clone();
            // The card's writes: dwords and single bytes; the title's: some
            // in the same dwords, some the same values.
            for _ in 0..random() % 12 {
                if n > 0 {
                    let i = random() as usize % n;
                    now[i] = random() as u8;
                }
                let i = random() as usize % 512;
                title[i] = if (from..to).contains(&i) && round % 3 == 0 { now[i - from] } else { random() as u8 };
            }
            if round % 7 == 0 {
                now.iter_mut().for_each(|b| *b = b.wrapping_add(1));
            }
            // SAFETY: inside the allocation and the vectors.
            let done = unsafe {
                std::ptr::copy_nonoverlapping(title.as_ptr(), pages.0, 512);
                merge(pages.0.add(from), now.as_ptr(), held.as_mut_ptr(), n, round % 2 == 0)
            };
            assert!(done.there);
            // SAFETY: inside the allocation.
            let there = unsafe { std::slice::from_raw_parts(pages.0, 512) };
            for i in 0..512 {
                let wrote = (from..to).contains(&i) && now[i - from] != was[i - from];
                let expect = if wrote { now[i - from] } else { title[i] };
                assert_eq!(there[i], expect, "round {round} byte {i} of {from}..{to}");
            }
            assert_eq!(held, now, "round {round}");
            assert_eq!(done.new == 0, was == now);
            // Found merged already.
            // SAFETY: as above.
            let again = unsafe { merge(pages.0.add(from), now.as_ptr(), held.as_mut_ptr(), n, false) };
            assert_eq!(again, Merged { new: 0, dwords: 0, there: true });
        }
    }

    /// A changed snapshot requests a store even if the destination already
    /// holds the requested bytes. All store widths report a read-only page.
    #[test]
    fn a_changed_put_requires_write_access() {
        assert!(on());
        let page = Pages::new(4096);
        let was = [0u8; 32];
        for words in [1, 8] {
            let mut now = was;
            for word in now.chunks_exact_mut(4).take(words) {
                word[0] = 1;
                word[2] = 2;
            }
            // SAFETY: our own page and snapshots; restore the page for the next case.
            unsafe {
                std::ptr::copy_nonoverlapping(now.as_ptr(), page.0, now.len());
                let mut old = 0;
                assert_ne!(VirtualProtect(page.0.cast(), 4096, PAGE_READONLY, &mut old), 0);
                assert!(!put_changed(page.0, &was, &now), "{words} mixed dwords");
                assert_ne!(VirtualProtect(page.0.cast(), 4096, PAGE_READWRITE, &mut old), 0);
            }
        }
    }

    /// Each of the sixteen byte masks, repeated over a block. A destination
    /// four bytes off a qword and a short final block also use the word path.
    #[test]
    fn repeated_byte_masks_preserve_the_other_lanes() {
        assert!(on());
        let pages = Pages::new(4096);
        for at in [0, 4] {
            for len in [28, 32, 60] {
                let was = vec![0; len];
                for mask in 0..16 {
                    let now: Vec<u8> = (0..len).map(|i| if mask & (1 << (i % 4)) != 0 { i as u8 + 1 } else { 0 }).collect();
                    let expected: Vec<_> = now.iter().map(|&b| if b != 0 { b } else { 0xEE }).collect();
                    let mut held = was.clone();
                    // SAFETY: the page and the independent snapshots cover every byte.
                    unsafe {
                        let dst = pages.0.add(at);
                        std::ptr::write_bytes(dst, 0xEE, len);
                        assert!(put_changed(dst, &was, &now));
                        assert_eq!(std::slice::from_raw_parts(dst, len), expected, "put {at} {len} {mask}");
                        std::ptr::write_bytes(dst, 0xEE, len);
                        assert!(merge(dst, now.as_ptr(), held.as_mut_ptr(), len, false).there);
                        assert_eq!(std::slice::from_raw_parts(dst, len), expected, "merge {at} {len} {mask}");
                    }
                    assert_eq!(held, now);
                }
            }
        }
    }

    /// A write fault stops the real store after the merge read title memory.
    /// The title's store into the same dword must survive when the store resumes.
    #[test]
    fn a_title_byte_stored_after_the_merge_read_survives() {
        use std::cell::Cell;
        use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
        use windows_sys::Win32::System::Diagnostics::Debug::{
            AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
            EXCEPTION_POINTERS, RemoveVectoredExceptionHandler,
        };

        thread_local! { static PAGE: Cell<usize> = const { Cell::new(0) }; }
        struct Handler(*mut std::ffi::c_void);
        impl Drop for Handler {
            fn drop(&mut self) {
                PAGE.set(0);
                // SAFETY: this guard owns the registered handler.
                unsafe { RemoveVectoredExceptionHandler(self.0) };
            }
        }
        unsafe extern "system" fn interpose(info: *mut EXCEPTION_POINTERS) -> i32 {
            // SAFETY: the system is reporting this exception.
            let record = unsafe { &*(*info).ExceptionRecord };
            let at = PAGE.try_with(Cell::get).unwrap_or(0);
            if at == 0 || record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || record.NumberParameters < 2
                || record.ExceptionInformation[0] != 1 || record.ExceptionInformation[1] != at
            {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let mut old = 0;
            // SAFETY: this is the test's private page, protected below.
            unsafe {
                if VirtualProtect(at as _, 4096, PAGE_READWRITE, &mut old) == 0 {
                    return EXCEPTION_CONTINUE_SEARCH;
                }
                ((at + 1) as *mut u8).write_volatile(0xB2);
            }
            PAGE.set(0);
            EXCEPTION_CONTINUE_EXECUTION
        }

        assert!(on()); // Installs the production handler before we register ours in front.
        // A single byte, then two nonadjacent bytes with one dword active
        // and with all eight active. Both compare/exchange paths must retry.
        for (third, words) in [(0, 1), (0xC3, 1), (0xC3, 8)] {
            let page = Pages::new(4096);
            let mut held = [0u8; 32];
            let mut now = held;
            for word in now.chunks_exact_mut(4).take(words) {
                word[0] = 0xA1;
                word[2] = third;
            }
            // SAFETY: only this block uses the page; the handler is removed before it is freed.
            let (done, bytes) = unsafe {
                let mut old = 0;
                assert_ne!(VirtualProtect(page.0.cast(), 4096, PAGE_READONLY, &mut old), 0);
                let handler = AddVectoredExceptionHandler(1, Some(interpose));
                assert!(!handler.is_null());
                let _handler = Handler(handler);
                PAGE.set(page.0.addr());
                let done = merge(page.0, now.as_ptr(), held.as_mut_ptr(), now.len(), false);
                assert_eq!(PAGE.get(), 0, "the store must reach the interposition point");
                (done, page.0.cast::<[u8; 4]>().read())
            };
            assert!(done.there);
            assert_eq!(held, now);
            assert_eq!(bytes, [0xA1, 0xB2, third, 0]);
        }
    }

    /// Title memory that is not there: what the card wrote stays to be
    /// looked at again, or is taken, as asked; a page that only cannot be
    /// written counts the same.
    #[test]
    fn a_merge_into_missing_memory_fails() {
        assert!(on());
        let pages = Pages::new(1 << 13);
        let mut old = 0;
        for (missing, take) in [(true, false), (true, true), (false, false), (false, true)] {
            for (at, len) in [(0usize, 4096usize), (4, 64), (7, 1), (40, 100)] {
                let was = vec![1u8; len];
                let mut now = was.clone();
                now[len - 1] = 9;
                let mut held = was.clone();
                // SAFETY: our allocation.
                let done = unsafe {
                    if missing {
                        VirtualFree(pages.0.cast(), 4096, MEM_DECOMMIT);
                    } else {
                        VirtualProtect(pages.0.cast(), 4096, PAGE_READONLY, &mut old);
                    }
                    let done = merge(pages.0.add(at), now.as_ptr(), held.as_mut_ptr(), len, take);
                    VirtualAlloc(pages.0.cast(), 4096, MEM_COMMIT, PAGE_READWRITE);
                    VirtualProtect(pages.0.cast(), 4096, PAGE_READWRITE, &mut old);
                    done
                };
                assert!(!done.there);
                assert_eq!(held, if take { now.clone() } else { was.clone() }, "{missing} {take} {at} {len}");
                // Nothing to put: nothing fails.
                let mut held = now.clone();
                // SAFETY: as above; the addresses are no one's.
                let done = unsafe { merge(std::ptr::without_provenance_mut(0x1000 + at), now.as_ptr(), held.as_mut_ptr(), len, take) };
                assert!(done.there && done.new == 0);
            }
        }
    }

    /// [`merge`] beside threads that write other dwords of the same memory:
    /// none of their writes is lost or undone.
    #[test]
    fn merges_undo_no_write_of_other_threads() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        assert!(on());
        let pages = Pages::new(1 << 12);
        let base = pages.0 as usize;
        // SAFETY: committed, aligned memory, only touched as atomics or by
        // the merge's stores of whole dwords.
        let dword = |i: usize| unsafe { &*((base + i * 4) as *const AtomicU32) };
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            let writers: Vec<_> = (0..2usize)
                .map(|w| {
                    let stop = &stop;
                    s.spawn(move || {
                        let mut value = 1u32;
                        while !stop.load(Ordering::Relaxed) {
                            for i in (w..1024).step_by(4) {
                                // This thread's own dword: nobody else's value.
                                assert_eq!(dword(i).load(Ordering::Relaxed), value - 1, "dword {i}");
                                dword(i).store(value, Ordering::Relaxed);
                            }
                            value += 1;
                        }
                    })
                })
                .collect();
            // The card's dwords: every fourth, from the third on.
            let mut held = vec![0u8; 4096];
            for round in 1..3000u32 {
                let mut now = held.clone();
                for i in (2..1024).step_by(4) {
                    if i * 7 % 5 != round as usize % 5 {
                        now[i * 4..i * 4 + 4].copy_from_slice(&(round + i as u32).to_le_bytes());
                    }
                }
                // SAFETY: the allocation, whole.
                let done = unsafe { merge(base as *mut u8, now.as_ptr(), held.as_mut_ptr(), 4096, false) };
                assert!(done.there);
                for i in (2..1024).step_by(4) {
                    let expect = u32::from_le_bytes(now[i * 4..i * 4 + 4].try_into().unwrap());
                    assert_eq!(dword(i).load(Ordering::Relaxed), expect);
                }
                for i in (3..1024).step_by(4) {
                    assert_eq!(dword(i).load(Ordering::Relaxed), 0);
                }
            }
            stop.store(true, Ordering::Relaxed);
            for w in writers {
                w.join().expect("no write was undone");
            }
        });
    }

    #[test]
    fn differences_are_seen_wherever_they_are() {
        for len in [0usize, 1, 31, 32, 33, 127, 128, 129, 200] {
            let a = vec![7u8; len];
            // SAFETY: the vectors' bytes.
            assert!(!unsafe { differ(a.as_ptr(), a.clone().as_ptr(), len) });
            for at in 0..len {
                let mut b = a.clone();
                b[at] = 8;
                // SAFETY: as above.
                assert!(unsafe { differ(a.as_ptr(), b.as_ptr(), len) }, "{len} {at}");
            }
        }
    }

    /// What the copies cost (ignored: a measurement): 64 KiB pieces of
    /// scattered memory into a buffer the card reads, by the kernel and here.
    #[test]
    #[ignore]
    fn copy_costs() {
        use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        assert!(on());
        let Some(host) = crate::host::host() else { return };
        const N: usize = 128 << 20;
        let from = Pages::new(N);
        from.fill();
        let (_buffer, shared) = host.shared_buffer(N as u64).expect("a shared buffer");
        let plain = Pages::new(N);
        plain.fill();
        for (what, to) in [("a buffer the card reads", shared), ("plain memory", plain.0)] {
            for piece in [256usize, 4 << 10, 64 << 10] {
                let count = (N / piece).min(4096);
                // A different, scattered piece each time.
                let at = |i: usize| (i * 7919 % (N / piece)) * piece;
                let time = |f: &dyn Fn(usize) -> bool| {
                    let mut best = f64::MAX;
                    for _ in 0..5 {
                        let t = std::time::Instant::now();
                        for i in 0..count {
                            assert!(f(at(i)));
                        }
                        best = best.min(t.elapsed().as_secs_f64());
                    }
                    (best * 1e6 / count as f64, count as f64 * piece as f64 / best / 1e9)
                };
                // SAFETY: inside the buffers.
                let kernel = time(&|o| unsafe {
                    let mut done = 0;
                    ReadProcessMemory(GetCurrentProcess(), from.0.add(o).cast(), to.add(o).cast(), piece, &mut done) != 0
                });
                // SAFETY: as above.
                let here = time(&|o| unsafe { copy(to.add(o), from.0.add(o), piece) });
                // SAFETY: as above.
                let std_copy = time(&|o| unsafe {
                    std::ptr::copy_nonoverlapping(from.0.add(o), to.add(o), piece);
                    true
                });
                println!(
                    "{piece:>6} bytes into {what}: kernel {:.2} us ({:.1} GB/s), rep movsb {:.2} us ({:.1} GB/s), memcpy {:.2} us ({:.1} GB/s)",
                    kernel.0, kernel.1, here.0, here.1, std_copy.0, std_copy.1
                );
            }
        }
    }

    /// Missing, forbidden and read-only pages: the copy fails, at any byte,
    /// and the process goes on.
    #[test]
    fn faults_are_failures() {
        assert!(on());
        let (a, b) = (Pages::new(3 << 12), Pages::new(3 << 12));
        a.fill();
        let mut old = 0;
        // SAFETY: pages of our allocations.
        unsafe {
            assert!(copy(b.0, a.0, b.1));
            VirtualProtect(a.0.add(4096).cast(), 4096, PAGE_NOACCESS, &mut old);
            assert!(!copy(b.0, a.0, b.1));
            assert!(copy(b.0, a.0, 4096));
            // The short form's three loops (128 bytes, 32 bytes, single
            // bytes) each meet the forbidden page.
            assert!(!copy(b.0, a.0.add(2048), 4096));
            assert!(!copy(b.0, a.0.add(4050), 120));
            assert!(!copy(b.0, a.0.add(4000), 100));
            assert!(!copy(b.0, a.0.add(4090), 10));
            assert!(!copy(b.0, a.0.add(8191), 1));
            assert!(copy(b.0, a.0.add(8192), 4096));
            VirtualProtect(a.0.add(4096).cast(), 4096, PAGE_READWRITE, &mut old);
            VirtualFree(a.0.add(8192).cast(), 4096, MEM_DECOMMIT);
            assert!(!copy(b.0, a.0, b.1));
            VirtualProtect(b.0.add(4096).cast(), 4096, PAGE_READONLY, &mut old);
            assert!(!copy(b.0, a.0, 8192));
            // (The short form, stopped by a page it may not write.)
            assert!(!copy(b.0.add(2048), a.0, 4096));
            assert!(!copy(b.0.add(4090), a.0, 10));
            assert!(!copy(std::ptr::without_provenance_mut(0x10), a.0, 4));
            assert!(!copy(b.0, std::ptr::without_provenance(usize::MAX - 7), 4));
            VirtualProtect(b.0.add(4096).cast(), 4096, PAGE_READWRITE, &mut old);
        }
        // Many faults, on several threads at once.
        let at = a.0 as usize;
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(move || {
                    let mut to = [0u8; 64];
                    for _ in 0..500 {
                        // SAFETY: a decommitted page and our own buffer.
                        assert!(!unsafe { copy(to.as_mut_ptr(), (at + 8192) as *const u8, 64) });
                    }
                });
            }
        });
    }
}
