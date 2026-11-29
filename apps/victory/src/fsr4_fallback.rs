//! Opt-in patch for the retail image's FSR4 ACO fallback fail-fast.
//!
//! With a PC `amd_fidelityfx_upscaler_dx12.dll` supplied through
//! `VICTORY_FSR_DLL`, this build's FidelityFX loader can fail to deserialize its
//! ACO compute pipeline cache (`0x80004001`), fall back to NewBE, and then reach
//! a stock-title watchdog trap: `mov dword ptr [0], 0; int3`. The run ended with
//! `0xc0000005` at `victory-image-b99f876b74d4a77f.dll+0x2215c35`; the same RVA
//! appears in the title's own crash log beside the ACO fallback messages.
//!
//! Setting `VICTORY_FSR4_FALLBACK=1` replaces the two traps with NOPs before the
//! image is mapped. Both fall-throughs land on an instruction boundary and
//! reach a normal `ret`, so this only lets the fallback continue instead of
//! terminating the process. It is off by default and checks the exact stock
//! bytes and the retail build hash before writing anything.

use anyhow::{Context, Result, ensure};
use victory_loader::PreparedImage;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// RVA `0x2215c35`: 11-byte `mov dword ptr [0], 0` plus `int3`.
const TRAP_A_RVA: u32 = 0x0022_15c35;
const TRAP_A_STOCK: [u8; 12] = [0xc7, 0x04, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0xcc];

/// RVA `0x2215da9`: the same 11-byte write, `xor eax, eax`, then `int3`.
/// The `xor` must be NOPed too: fall-through moves EAX into EBP as a loop
/// counter, and forcing it to zero changes the loop's behaviour.
const TRAP_B_RVA: u32 = 0x0022_15da9;
const TRAP_B_STOCK: [u8; 14] = [0xc7, 0x04, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0x31, 0xc0, 0xcc];

/// Patches the image only when `VICTORY_FSR4_FALLBACK=1`. Returns whether the
/// image was changed; the caller must then use a separate cache subfolder so a
/// patched image cannot collide with an unpatched one of the same build hash.
pub(super) fn maybe_patch(image: &mut PreparedImage) -> Result<bool> {
    let asked = std::env::var("VICTORY_FSR4_FALLBACK").is_ok_and(|v| v.trim() == "1");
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
    patch(image, TRAP_A_RVA, TRAP_A_STOCK, "the first FSR4 fallback trap")?;
    patch(image, TRAP_B_RVA, TRAP_B_STOCK, "the second FSR4 fallback trap")?;
    Ok(true)
}

fn patch<const N: usize>(image: &mut PreparedImage, rva: u32, stock: [u8; N], what: &str) -> Result<()> {
    let offset = image
        .info
        .rva_to_file_offset(rva)
        .with_context(|| format!("{what} missing from the image"))? as usize;
    let field = image
        .bytes
        .get_mut(offset..offset + N)
        .with_context(|| format!("incomplete {what}"))?;
    ensure!(
        field == stock.as_slice(),
        "unexpected bytes at {rva:#x}; refusing to patch {what}"
    );
    field.fill(0x90);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the retail executable named by `VICTORY_FSR4_FALLBACK_TEST_IMAGE`
    /// (not part of the repository): both traps hold the stock bytes once,
    /// are refused on a second pass, and are never touched when not asked.
    #[test]
    fn patches_only_the_retail_traps_when_asked() {
        let Some(path) = std::env::var_os("VICTORY_FSR4_FALLBACK_TEST_IMAGE") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let mut image = victory_loader::prepare(&bytes).unwrap();
        assert!(!patch_if(&mut image, false).unwrap());
        assert_eq!(field(&image, TRAP_A_RVA), TRAP_A_STOCK);
        assert_eq!(field(&image, TRAP_B_RVA), TRAP_B_STOCK);

        assert!(patch_if(&mut image, true).unwrap());
        assert_eq!(field(&image, TRAP_A_RVA), [0x90; TRAP_A_STOCK.len()]);
        assert_eq!(field(&image, TRAP_B_RVA), [0x90; TRAP_B_STOCK.len()]);

        // The stock bytes are gone, so a second attempt must refuse rather
        // than NOP whatever the first patch left there.
        assert!(patch_if(&mut image, true).is_err());
    }

    fn field<const N: usize>(image: &PreparedImage, rva: u32) -> [u8; N] {
        let offset = image.info.rva_to_file_offset(rva).unwrap() as usize;
        image.bytes[offset..offset + N].try_into().unwrap()
    }
}
