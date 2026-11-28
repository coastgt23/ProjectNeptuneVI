//! The colour DLSS upscales, made safe first (`VICTORY_DLSS_CLAMP`, on with
//! DLSS upscaling): a compute pass of ours, recorded in the title's list right
//! before the evaluation, copies the title's colour into a texture of ours
//! with every NaN made 0, every negative value 0 and everything above the
//! limit (an infinity too) the limit; alpha passes through. That copy is
//! tagged as DLSS's input colour; the title's colour is left as it was, in
//! the state it was in.
//!
//! Why: on the Series X path (the image patched onto the FidelityFX path)
//! the sun's disc and its brightest glints came out of DLSS black, where the
//! title's own FSR shows them. The translator's NaN guard covers the colour
//! exports of pixel programs but not every typed store of a compute pass,
//! and DLSS turns a NaN, an infinity or a value past what it can hold into
//! black. (Not proven: the line below says the colour's size and format, and
//! the frames after say whether the pass runs.)
//!
//! The program is HLSL compiled once by the system's compiler, a 5.1 shader
//! with its root signature inside, as `crate::indirect` compiles its clamp.
//! The copy is made once per size and format and kept; its two descriptors
//! live in a small shader-visible heap of ours, written only when a colour
//! texture or the copy is new. Nothing is waited for or made per frame.
//! The title's heaps, root signature and pipeline are set again after it by
//! `crate::list::external` (`State::after_external`).

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

use crate::host::{HostList, transition};

/// `VICTORY_DLSS_CLAMP` unset: the limit.
pub const DEFAULT_LIMIT: f32 = 8192.0;

/// The limit `VICTORY_DLSS_CLAMP` asks for: unset, empty or not a positive
/// number is [`DEFAULT_LIMIT`]; `0` (or `off`) is no pass at all.
pub fn limit_of(value: Option<&str>) -> Option<f32> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Some(DEFAULT_LIMIT);
    };
    if value == "0" || value.eq_ignore_ascii_case("off") {
        return None;
    }
    match value.parse::<f32>() {
        Ok(limit) if limit.is_finite() && limit > 0.0 => Some(limit),
        _ => Some(DEFAULT_LIMIT),
    }
}

/// The limit in use, read once.
pub(super) fn limit() -> Option<f32> {
    static LIMIT: OnceLock<Option<f32>> = OnceLock::new();
    *LIMIT.get_or_init(|| limit_of(std::env::var("VICTORY_DLSS_CLAMP").ok().as_deref()))
}

/// How a colour format is read and what our copy of it is: the view's
/// format, the copy's, and whether the source can hold an infinity or NaN at
/// all. `None` for a format with nothing to make safe (normalised) or that
/// we do not read.
pub fn formats_for(format: DXGI_FORMAT) -> Option<(DXGI_FORMAT, DXGI_FORMAT, bool)> {
    Some(match format {
        DXGI_FORMAT_R32G32B32A32_FLOAT | DXGI_FORMAT_R32G32B32A32_TYPELESS => {
            (DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT, true)
        }
        DXGI_FORMAT_R32G32B32_FLOAT | DXGI_FORMAT_R32G32B32_TYPELESS => {
            (DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT, true)
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => {
            (DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true)
        }
        // Unsigned 11/11/10-bit floats: no negatives, but an exponent of all
        // ones is an infinity or a NaN as in float16; read into float16.
        DXGI_FORMAT_R11G11B10_FLOAT => (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true),
        // Shared exponent: no infinity or NaN, only large values.
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => (DXGI_FORMAT_R9G9B9E5_SHAREDEXP, DXGI_FORMAT_R16G16B16A16_FLOAT, false),
        _ => return None,
    })
}

const SOURCE: &str = r#"
#define RS "DescriptorTable(SRV(t0), UAV(u0)), RootConstants(num32BitConstants=3, b0)"
Texture2D<float4> src : register(t0);
RWTexture2D<float4> dst : register(u0);
cbuffer Limits : register(b0) { uint width; uint height; float limit; };

float safe(float v) {
    // A NaN by its bits (a compare would be false either way).
    if ((asuint(v) & 0x7fffffffu) > 0x7f800000u) return 0.0;
    if (v <= 0.0) return 0.0;
    return v >= limit ? limit : v;
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) return;
    float4 c = src.Load(int3(id.xy, 0));
    dst[id.xy] = float4(safe(c.r), safe(c.g), safe(c.b), c.a);
}
"#;

/// Colour textures the heap has descriptors for at once.
const ENTRIES: usize = 8;
/// Shader resource state for both stages (what DLSS is told our copy is in,
/// between passes).
const READ: u32 = 0xc0;
const COMPUTE_READ: u32 = 0x40;
const UNORDERED: u32 = 0x8;

struct Program {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    step: u32,
}

/// Our copy for one size and format.
struct Copy {
    size: [u32; 2],
    format: DXGI_FORMAT,
    texture: ID3D12Resource,
}

/// A colour texture with its descriptors (the source held, so that its
/// address names it while the entry lives), at slots `2 * index`.
struct Entry {
    source: ID3D12Resource,
    copy: ID3D12Resource,
}

#[derive(Default)]
struct Pass {
    /// `None` before the first try; `Some(None)` if the program could not be made.
    program: Option<Option<Program>>,
    copy: Option<Copy>,
    /// By pair of slots; a new colour texture takes the pair after the last
    /// one written, so a pair is written again only eight textures later.
    entries: Vec<Option<Entry>>,
    next: usize,
    /// The colour's size and format as last said in the log.
    seen: Option<([u32; 2], i32)>,
}

// SAFETY: D3D12 objects are free-threaded; one caller at a time (the mutex).
unsafe impl Send for Pass {}

static PASS: Mutex<Option<Pass>> = Mutex::new(None);

/// Passes recorded since the last frame-rate line.
pub(super) static RECORDED: AtomicU64 = AtomicU64::new(0);

macro_rules! once {
    ($level:ident, $($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::$level!($($arg)*));
    }};
}

fn make_program(device: &ID3D12Device) -> Result<Program, String> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("dlss_colour_clamp"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        let text = errors.map(|errors| {
            // SAFETY: the blob's own bytes.
            let bytes = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize()) };
            String::from_utf8_lossy(bytes).into_owned()
        });
        return Err(format!("the program did not compile: {e} {}", text.unwrap_or_default()));
    }
    let code = code.ok_or("the compiler gave no program")?;
    // SAFETY: the blob's own bytes; the root signature is inside the shader.
    unsafe {
        let bytes = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).map_err(|e| e.to_string())?;
        let pso: ID3D12PipelineState = device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
                ..Default::default()
            })
            .map_err(|e| e.to_string())?;
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: (ENTRIES * 2) as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .map_err(|e| e.to_string())?;
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        Ok(Program { root, pso, heap, step })
    }
}

/// Records the pass into `list` for the title's `colour` (in host state
/// `state`, which it is left in), reading `render`'s top left: our copy and
/// the state it is in for DLSS, or `None` (logged once why) for the title's
/// colour as it is.
pub(super) fn record(list: &HostList, colour: &ID3D12Resource, state: u32, render: [u32; 2]) -> Option<(ID3D12Resource, u32)> {
    let limit = limit()?;
    let device = &crate::host::host()?.device;
    // SAFETY: a live texture.
    let desc = unsafe { colour.GetDesc() };
    let plain = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && desc.DepthOrArraySize == 1 && desc.SampleDesc.Count == 1;
    let size = [desc.Width as u32, desc.Height];
    let found = formats_for(desc.Format).filter(|_| plain);
    let mut guard = PASS.lock().unwrap_or_else(|e| e.into_inner());
    let pass = guard.get_or_insert_with(Pass::default);
    if pass.seen != Some((size, desc.Format.0)) {
        pass.seen = Some((size, desc.Format.0));
        tracing::info!(
            width = size[0],
            height = size[1],
            format = desc.Format.0,
            levels = desc.MipLevels,
            plain,
            state = format_args!("{state:#x}"),
            render = ?render,
            limit,
            copy_format = found.map_or(0, |f| f.1.0),
            can_hold_infinity = found.is_some_and(|f| f.2),
            "DLSS colour clamp (VICTORY_DLSS_CLAMP): the title's colour as DLSS's input sees it (first time, or another size or format); {}",
            match found {
                None => "not a float format we clamp: handed to DLSS as it is",
                Some((_, _, false)) => "this format holds no infinity or NaN: only values above the limit are clamped",
                Some(_) => "NaN, negative and above-the-limit values (infinities too) are made safe",
            }
        );
    }
    let (view_format, copy_format, _) = found?;
    if pass.program.is_none() {
        pass.program = Some(match make_program(device) {
            Ok(p) => Some(p),
            Err(why) => {
                tracing::warn!("DLSS colour clamp: {why}; DLSS is given the title's colour as it is");
                None
            }
        });
    }
    let Some(Some(program)) = pass.program.as_ref() else { return None };
    // Our copy at this size and format, made once and kept.
    if pass.copy.as_ref().is_none_or(|c| c.size != size || c.format != copy_format) {
        match super::texture(device, size, copy_format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, READ) {
            Ok(texture) => {
                pass.copy = Some(Copy { size, format: copy_format, texture });
                // Descriptors that name the old copy are made again (in
                // pairs not written last).
                pass.entries.iter_mut().for_each(|e| *e = None);
            }
            Err(e) => {
                once!(warn, error = %e, "DLSS colour clamp: no texture for the copy; DLSS is given the title's colour as it is");
                return None;
            }
        }
    }
    let copy = pass.copy.as_ref()?.texture.clone();
    // The descriptors of this colour texture: kept from an earlier frame, or
    // written into the oldest pair of slots.
    if pass.entries.is_empty() {
        pass.entries.resize_with(ENTRIES, || None);
    }
    let index = match pass.entries.iter().position(|e| e.as_ref().is_some_and(|e| e.source.as_raw() == colour.as_raw())) {
        Some(i) => i,
        None => {
            let i = pass.next % ENTRIES;
            pass.next = pass.next.wrapping_add(1);
            // SAFETY: plain descriptor writes into our heap at slots no list in
            // flight names (the oldest of eight pairs).
            unsafe {
                let base = program.heap.GetCPUDescriptorHandleForHeapStart();
                let at = |slot: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: base.ptr + slot * program.step as usize };
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: view_format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
                    },
                };
                device.CreateShaderResourceView(colour, Some(&srv), at(2 * i));
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: copy_format,
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
                };
                device.CreateUnorderedAccessView(&copy, None, Some(&uav), at(2 * i + 1));
            }
            pass.entries[i] = Some(Entry { source: colour.clone(), copy: copy.clone() });
            i
        }
    };
    debug_assert!(pass.entries[index].as_ref().is_some_and(|e| e.copy.as_raw() == copy.as_raw()));
    let extent = [render[0].min(size[0]).max(1), render[1].min(size[1]).max(1)];
    let state_of = |s: u32| D3D12_RESOURCE_STATES(s as i32);
    // The title's colour readable by a compute program for the pass, and back
    // after it; our copy written, then read.
    let source_moves = state & COMPUTE_READ == 0;
    // SAFETY: an open list; live textures in the states named; our heap,
    // root signature and pipeline, which the title's are set again after
    // (`State::after_external`).
    unsafe {
        let l = &list.list;
        let mut before = vec![transition(&copy, state_of(READ), state_of(UNORDERED))];
        if source_moves {
            before.push(transition(colour, state_of(state), state_of(COMPUTE_READ)));
        }
        l.ResourceBarrier(&before);
        l.SetDescriptorHeaps(&[Some(program.heap.clone())]);
        l.SetComputeRootSignature(&program.root);
        l.SetPipelineState(&program.pso);
        let gpu = program.heap.GetGPUDescriptorHandleForHeapStart();
        l.SetComputeRootDescriptorTable(0, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + (2 * index) as u64 * u64::from(program.step) });
        let constants = [extent[0], extent[1], limit.to_bits()];
        l.SetComputeRoot32BitConstants(1, 3, constants.as_ptr().cast(), 0);
        l.Dispatch(extent[0].div_ceil(8), extent[1].div_ceil(8), 1);
        let mut after = vec![transition(&copy, state_of(UNORDERED), state_of(READ))];
        if source_moves {
            after.push(transition(colour, state_of(COMPUTE_READ), state_of(state)));
        }
        l.ResourceBarrier(&after);
    }
    list.keep(&copy);
    list.keep(&program.heap);
    RECORDED.fetch_add(1, Relaxed);
    Some((copy, READ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_as_a_limit() {
        assert_eq!(limit_of(None), Some(DEFAULT_LIMIT));
        assert_eq!(limit_of(Some("")), Some(DEFAULT_LIMIT));
        assert_eq!(limit_of(Some("0")), None);
        assert_eq!(limit_of(Some(" off ")), None);
        assert_eq!(limit_of(Some("1000")), Some(1000.0));
        assert_eq!(limit_of(Some("-3")), Some(DEFAULT_LIMIT));
        assert_eq!(limit_of(Some("inf")), Some(DEFAULT_LIMIT));
        assert_eq!(limit_of(Some("x")), Some(DEFAULT_LIMIT));
    }

    #[test]
    fn float_colours_are_clamped_into_a_float_copy() {
        assert_eq!(
            formats_for(DXGI_FORMAT_R16G16B16A16_TYPELESS),
            Some((DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true))
        );
        assert_eq!(formats_for(DXGI_FORMAT_R11G11B10_FLOAT).map(|f| f.1), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert_eq!(formats_for(DXGI_FORMAT_R9G9B9E5_SHAREDEXP).map(|f| f.2), Some(false));
        assert_eq!(formats_for(DXGI_FORMAT_R32G32B32_FLOAT).map(|f| f.1), Some(DXGI_FORMAT_R32G32B32A32_FLOAT));
        assert_eq!(formats_for(DXGI_FORMAT_R8G8B8A8_UNORM), None);
        assert_eq!(formats_for(DXGI_FORMAT_R10G10B10A2_UNORM), None);
    }
}
