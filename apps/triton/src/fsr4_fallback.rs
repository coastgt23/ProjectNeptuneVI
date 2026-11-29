//! Opt-in patch for the retail image's FSR4 ACO fallback fail-fast.
//!
//! With a PC `amd_fidelityfx_upscaler_dx12.dll` supplied through
//! `TRITON_FSR_DLL`, this build's FidelityFX loader can fail to deserialize its
//! ACO compute pipeline cache (`0x80004001`), fall back to NewBE, and then reach
//! a stock-title watchdog trap. The first observed run ended with
//! `0xc0000005` at `triton-image-b99f876b74d4a77f.dll+0x2215c35`; a later run
//! with those two traps patched reached `+0x23cf683` instead. Both are the
//! same kind of unconditional poison write: the first builds the obfuscated
//! string `"GPU Loc Sig"`, the second is called from the watchdog's callback
//! path, and neither is meant to return.
//!
//! Setting `TRITON_FSR4_FALLBACK=1` replaces every verified poison site with
//! NOPs before the image is mapped. Each fall-through lands on an instruction
//! boundary and reaches ordinary code, so this only lets the fallback continue
//! instead of terminating the process. It is off by default and checks the
//! exact stock bytes and the retail build hash before writing anything.

use anyhow::{Context, Result, ensure};
use triton_loader::PreparedImage;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// One verified poison site: an instruction sequence that writes to address 0
/// and is only reachable from the fallback/watchdog fail-fast path.
struct Trap {
    rva: u32,
    stock: &'static [u8],
    what: &'static str,
}

/// RVA `0x2215c35`: 11-byte `mov dword ptr [0], 0` plus `int3`.
const TRAP_A: Trap = Trap {
    rva: 0x0022_15c35,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0xcc],
    what: "the first FSR4 fallback trap",
};

/// RVA `0x2215da9`: the same 11-byte write, `xor eax, eax`, then `int3`.
/// The `xor` must be NOPed too: fall-through moves EAX into EBP as a loop
/// counter, and forcing it to zero changes the loop's behaviour.
const TRAP_B: Trap = Trap {
    rva: 0x0022_15da9,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0x31, 0xc0, 0xcc],
    what: "the second FSR4 fallback trap",
};

/// RVA `0x23cf683`: the `"GPU Loc Sig"` callback writes
/// `0x4d8bd421` to address 0, then restores the stack and returns. The
/// 11-byte write is NOPed and the original `add rsp, 0x48; ret` remains.
const TRAP_C: Trap = Trap {
    rva: 0x0023_cf683,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0x21, 0xd4, 0x8b, 0x4d],
    what: "the GPU Loc Sig watchdog callback",
};

/// The remaining standalone poison callbacks: each is an 11-byte null write
/// followed by `ret`, so NOPing the write leaves a normal return.
const TRAP_D: Trap = Trap {
    rva: 0x0025_8b000,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0x4b, 0xe9, 0xf1, 0x2e],
    what: "the first standalone watchdog callback",
};
const TRAP_E: Trap = Trap {
    rva: 0x0029_e0880,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0xe1, 0x5e, 0x79, 0x4d],
    what: "the second standalone watchdog callback",
};
const TRAP_F: Trap = Trap {
    rva: 0x0039_0e0c0,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0x78, 0xe7, 0x0e, 0xb9],
    what: "the third standalone watchdog callback",
};
const TRAP_G: Trap = Trap {
    rva: 0x0040_2ac70,
    stock: &[0xc7, 0x04, 0x25, 0, 0, 0, 0, 0x88, 0x30, 0x28, 0x18],
    what: "the fourth standalone watchdog callback",
};

const TRAPS: [&Trap; 7] = [&TRAP_A, &TRAP_B, &TRAP_C, &TRAP_D, &TRAP_E, &TRAP_F, &TRAP_G];

/// Patches the image only when `TRITON_FSR4_FALLBACK=1`. Returns whether the
/// image was changed; the caller must then use a separate cache subfolder so a
/// patched image cannot collide with an unpatched one of the same build hash.
pub(super) fn maybe_patch(image: &mut PreparedImage) -> Result<bool> {
    let asked = std::env::var("TRITON_FSR4_FALLBACK").is_ok_and(|v| v.trim() == "1");
    patch_if(image, asked)
}

fn patch_if(image: &mut PreparedImage, asked: bool) -> Result<bool> {
    if !asked {
        return Ok(false);
    }
    ensure!(
        image.original_hash.to_hex().as_str() == RETAIL_BUILD,
        "the FSR4 fallback patch is only known for the retail build {RETAIL_BUILD}"
    );
    for trap in TRAPS {
        patch(image, trap)?;
    }
    Ok(true)
}

fn patch(image: &mut PreparedImage, trap: &Trap) -> Result<()> {
    let offset = image
        .info
        .rva_to_file_offset(trap.rva)
        .with_context(|| format!("{} missing from the image", trap.what))? as usize;
    let field = image
        .bytes
        .get_mut(offset..offset + trap.stock.len())
        .with_context(|| format!("incomplete {}", trap.what))?;
    ensure!(
        field == trap.stock,
        "unexpected bytes at {:#x}; refusing to patch {}",
        trap.rva,
        trap.what
    );
    field.fill(0x90);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the retail executable named by `TRITON_FSR4_FALLBACK_TEST_IMAGE`
    /// (not part of the repository): every trap holds its stock bytes once,
    /// all are refused on a second pass, and none is touched when not asked.
    #[test]
    fn patches_only_the_retail_traps_when_asked() {
        let Some(path) = std::env::var_os("TRITON_FSR4_FALLBACK_TEST_IMAGE") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let mut image = triton_loader::prepare(&bytes).unwrap();
        assert!(!patch_if(&mut image, false).unwrap());
        for trap in TRAPS {
            assert_eq!(field(&image, trap), trap.stock);
        }

        assert!(patch_if(&mut image, true).unwrap());
        for trap in TRAPS {
            assert_eq!(field(&image, trap), vec![0x90; trap.stock.len()]);
        }

        // The stock bytes are gone, so a second attempt must refuse rather
        // than NOP whatever the first patch left there.
        assert!(patch_if(&mut image, true).is_err());
    }

    fn field(image: &PreparedImage, trap: &Trap) -> Vec<u8> {
        let offset = image.info.rva_to_file_offset(trap.rva).unwrap() as usize;
        image.bytes[offset..offset + trap.stock.len()].to_vec()
    }
}
