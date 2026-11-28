//! The host mechanism matrix (`docs/unified-memory-tests.md`, "Host
//! mechanism matrix"): each way this PC's GPU could reach bytes the CPU
//! also stores, tried for each use the contract needs. A cell holds three
//! answers: what the D3D12 debug layer says of the calls (the runtime's
//! own reading of the state and aliasing rules), whether the bytes come
//! out right, and what it cost. Then witnesses W1 to W4 and W6 on the
//! shared candidates, and W5 with a fixed bound on every GPU loop.
//!
//! Synthetic bytes only. The probe has its own queues and memory; nothing
//! of a title's is touched and nothing of the runtime's changes. On the
//! card it runs from `card_matrix` (`VICTORY_INPLACE_TEST_CARD`); the suite
//! runs it on the software adapter.

use std::time::Instant;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_POINTLIST;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_UINT};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3, IDXGIDevice, IDXGIFactory4,
};
use windows::core::PCSTR;

use super::*;
use crate::host::transition;

/// The columns.
pub(crate) const CANDIDATES: [&str; 6] = [
    "OpenExistingHeapFromAddress",
    "OpenExistingHeapFromAddress1",
    "OpenExistingHeapFromFileMapping",
    "custom write-back heap",
    "GPU_UPLOAD",
    "explicit copies",
];
const ADDRESS: usize = 0;
const PART: usize = 1;
const SECTION: usize = 2;
const CUSTOM: usize = 3;
const UPLOAD: usize = 4;
const COPIES: usize = 5;

/// The rows. The first four are the GPU loads.
pub(crate) const USES: [&str; 12] = [
    "vertex data",
    "index data",
    "constants",
    "shader resource",
    "copy source",
    "copy destination",
    "unordered-access store",
    "indirect arguments",
    "CPU load after a fence",
    "a second queue while the first waits",
    "decommit and recommit",
    "largest heap",
];
const LARGEST: usize = 11;

#[derive(Clone)]
pub(crate) struct Cell {
    pub(crate) legal: String,
    pub(crate) works: String,
    pub(crate) cost: String,
}

pub(crate) struct Matrix {
    pub(crate) lines: Vec<String>,
    /// By use, then by candidate.
    pub(crate) cells: Vec<Vec<Option<Cell>>>,
}

impl Matrix {
    /// The shared candidates whose four GPU loads all read the bytes the
    /// CPU stored.
    pub(crate) fn loads_shared(&self) -> Vec<&'static str> {
        (0..COPIES)
            .filter(|&c| (0..4).all(|u| self.cells[u][c].as_ref().is_some_and(|cell| cell.works.starts_with("yes"))))
            .map(|c| CANDIDATES[c])
            .collect()
    }
}

type Answer = windows::core::Result<(String, String)>;

struct Program {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

struct Programs {
    copy: Program,
    constants: Program,
    store: Program,
    shapes: Program,
    mark: Program,
    vertex: Program,
    index: Program,
    w1: Program,
    w3: Program,
    w4: Program,
    w5: Program,
}

const COPY: &str = r#"
#define RS "SRV(t0), UAV(u0)"
ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)][numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) { dst.Store4(i * 16, src.Load4(i * 16)); }
"#;

const CONSTANTS: &str = r#"
#define RS "CBV(b0), UAV(u0)"
cbuffer k : register(b0) { uint4 v[4096]; };
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)][numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) { dst.Store4(i * 16, v[i]); }
"#;

/// Word `j` becomes `j ^ seed`, or with `bump` the word plus `bump`.
const STORE: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), UAV(u0)"
cbuffer k : register(b0) { uint seed; uint bump; };
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)][numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint4 w = (uint4(0, 1, 2, 3) + i * 4) ^ seed;
    [branch] if (bump != 0) { w = dst.Load4(i * 16) + bump; }
    dst.Store4(i * 16, w);
}
"#;

/// Stores of three shapes, `shape`: 0 four bytes a thread, 1 sixteen, 2
/// sixty-four in four stores; neighbouring threads store neighbouring
/// bytes.
const SHAPES: &str = r#"
#define RS "RootConstants(num32BitConstants=1, b0), UAV(u0)"
cbuffer k : register(b0) { uint shape; };
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)][numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    [branch] if (shape == 0) { dst.Store(i * 4, i); }
    else if (shape == 1) { dst.Store4(i * 16, uint4(i, i, i, i)); }
    else { [unroll] for (uint k = 0; k < 4; k++) { dst.Store4(i * 64 + k * 16, uint4(i, k, i, k)); } }
}
"#;

const MARK: &str = r#"
#define RS "UAV(u0)"
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)][numthreads(1, 1, 1)]
void main(uint3 g : SV_GroupID) { dst.Store(g.x * 4, g.x + 1); }
"#;

const VERTEX: &str = r#"
#define RS "RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT), UAV(u0)"
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)]
float4 main(uint4 v : V, uint i : SV_VertexID) : SV_Position { dst.Store4(i * 16, v); return float4(2, 2, 0, 1); }
"#;

const INDEX: &str = r#"
#define RS "UAV(u0)"
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)]
float4 main(uint i : SV_VertexID) : SV_Position { dst.Store(i * 4, i + 1); return float4(2, 2, 0, 1); }
"#;

/// The witnesses' single thread, at byte `at` of the subject. Every loop
/// stops at 4194304 iterations whatever it is given: a dispatch that does
/// not end resets the display driver.
const WITNESS: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), UAV(u0)"
cbuffer k : register(b0) { uint at; uint p; uint q; uint r; };
globallycoherent RWByteAddressBuffer b : register(u0);
[RootSignature(RS)][numthreads(1, 1, 1)]
void main() {
"#;

/// W1 and W2: words 1 to 4 incremented, word 5 loaded first so that its
/// line is in the GPU's caches, `p` turns of arithmetic in between.
const W1: &str = r#"
    uint4 w = b.Load4(at);
    uint x = w.x ^ b.Load(at + 16);
    [loop] for (uint i = 0; i < min(p, 4194304u); i++) { x = x * 1664525u + 1013904223u; }
    b.Store4(at, w + 1);
    b.Store(at + 64, x);
}
"#;

/// W3 and W6: y = x, then x = 0.
const W3: &str = r#"
    uint x = b.Load(at);
    b.Store(at + 4, x);
    b.Store(at, 0);
}
"#;

/// W4: a payload, then a flag.
const W4: &str = r#"
    b.Store(at, 2);
    DeviceMemoryBarrier();
    b.Store(at + 4, 1);
}
"#;

/// W5: W4, then up to `p` polls of the acknowledgement word (atomic reads
/// with `q`); the iteration that saw it, or all ones.
const W5: &str = r#"
    b.Store(at, 2);
    DeviceMemoryBarrier();
    b.Store(at + 4, 1);
    uint seen = 0xffffffffu;
    uint n = min(p, 4194304u);
    [loop] for (uint i = 0; i < n; i++) {
        uint a = 0;
        [branch] if (q != 0) { b.InterlockedAdd(at + 8, 0, a); } else { a = b.Load(at + 8); }
        if (a == 1) { seen = i; break; }
    }
    b.Store(at + 12, seen);
}
"#;

fn compile(source: &str, target: PCSTR) -> windows::core::Result<Vec<u8>> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; then the blobs'
    // own bytes.
    unsafe {
        let made = D3DCompile(source.as_ptr().cast(), source.len(), s!("matrix"), None, None, s!("main"), target, 0, 0, &mut code, Some(&mut errors));
        let text = |blob: &ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).into_owned();
        if let Err(e) = made {
            return Err(windows::core::Error::new(e.code(), errors.as_ref().map(text).unwrap_or_default()));
        }
        let code = code.ok_or_else(windows::core::Error::empty)?;
        Ok(std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec())
    }
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() }
}

fn compute(device: &ID3D12Device, source: &str) -> windows::core::Result<Program> {
    let code = compile(source, s!("cs_5_1"))?;
    // SAFETY: the bytecode holds the root signature; the description
    // borrows the root signature without releasing it.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: bytecode(&code),
            ..Default::default()
        })?;
        Ok(Program { root, pso })
    }
}

/// A vertex shader alone over points, nothing rasterized: what it stores
/// through its unordered-access view is the observation.
fn points(device: &ID3D12Device, source: &str, layout: bool) -> windows::core::Result<Program> {
    let code = compile(source, s!("vs_5_1"))?;
    let element = D3D12_INPUT_ELEMENT_DESC {
        SemanticName: s!("V"),
        SemanticIndex: 0,
        Format: DXGI_FORMAT_R32G32B32A32_UINT,
        InputSlot: 0,
        AlignedByteOffset: 0,
        InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
        InstanceDataStepRate: 0,
    };
    // SAFETY: as in `compute`; the element outlives the call.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
        let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            VS: bytecode(&code),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            InputLayout: if layout { D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: &element, NumElements: 1 } } else { Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let pso = device.CreateGraphicsPipelineState(&desc)?;
        Ok(Program { root, pso })
    }
}

fn programs(device: &ID3D12Device) -> windows::core::Result<Programs> {
    let witness = |body: &str| compute(device, &format!("{WITNESS}{body}"));
    Ok(Programs {
        copy: compute(device, COPY)?,
        constants: compute(device, CONSTANTS)?,
        store: compute(device, STORE)?,
        shapes: compute(device, SHAPES)?,
        mark: compute(device, MARK)?,
        vertex: points(device, VERTEX, true)?,
        index: points(device, INDEX, false)?,
        w1: witness(W1)?,
        w3: witness(W3)?,
        w4: witness(W4)?,
        w5: witness(W5)?,
    })
}

/// Two timestamps around recorded work, on the rig's queue.
struct Clock {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    per_ms: f64,
}

fn clock(rig: &Rig) -> windows::core::Result<Clock> {
    let back = rig.committed(D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_STATE_COPY_DEST)?;
    let mut heap: Option<ID3D12QueryHeap> = None;
    // SAFETY: plain creation and a plain query.
    unsafe {
        rig.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap)?;
        let frequency = rig.queue.GetTimestampFrequency()?;
        Ok(Clock { heap: heap.ok_or_else(windows::core::Error::empty)?, back, per_ms: frequency.max(1) as f64 / 1000.0 })
    }
}

/// GPU milliseconds of `record`, the best of five runs, each waited for.
/// The card's clocks move between runs (a 16 MiB copy measured 1.3 and
/// 11.6 ms a few milliseconds apart), so one run is not a cost.
fn timed(rig: &mut Rig, clock: &Clock, record: impl Fn(&ID3D12GraphicsCommandList)) -> windows::core::Result<f64> {
    let mut best = f64::MAX;
    for _ in 0..5 {
        rig.run(|l| {
            // SAFETY: an open list of ours and a heap of two timestamps,
            // which the readback buffer holds.
            unsafe { l.EndQuery(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0) };
            record(l);
            // SAFETY: as above.
            unsafe {
                l.EndQuery(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &clock.back, 0);
            }
        })?;
        let mut data = std::ptr::null_mut();
        // SAFETY: the mapping holds the two stamps until unmapped.
        unsafe {
            clock.back.Map(0, None, Some(&mut data))?;
            let [from, to] = data.cast::<[u64; 2]>().read();
            clock.back.Unmap(0, None);
            best = best.min(to.saturating_sub(from) as f64 / clock.per_ms);
        }
    }
    Ok(best)
}

/// About 300 ms of copies inside the card's memory, in lists of about
/// 50 ms, so that its clocks are up before anything is timed.
fn warm(rig: &mut Rig) -> windows::core::Result<()> {
    let bytes = 64 << 20;
    let (from, to) = (vram(&rig.device, bytes)?, vram(&rig.device, bytes)?);
    for _ in 0..6 {
        rig.run(|l| {
            for _ in 0..200 {
                // SAFETY: two live buffers of `bytes`, which stay in the copy
                // states they were promoted to; what `to` ends with is unused.
                unsafe { l.CopyBufferRegion(&to, 0, &from, 0, bytes as u64) };
            }
        })?;
    }
    Ok(())
}

fn made(device: &ID3D12Device, heap: &D3D12_HEAP_PROPERTIES, bytes: usize, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> windows::core::Result<ID3D12Resource> {
    let mut buffer: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    unsafe { device.CreateCommittedResource(heap, D3D12_HEAP_FLAG_NONE, &buffer_desc(bytes as u64, flags), state, None, &mut buffer)? };
    buffer.ok_or_else(windows::core::Error::empty)
}

/// A buffer in the card's own memory that shaders may write, zeroed (a
/// committed resource is, unless asked not to be).
fn vram(device: &ID3D12Device, bytes: usize) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    made(device, &heap, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON)
}

fn mapped(resource: &ID3D12Resource) -> windows::core::Result<*mut u8> {
    let mut at = std::ptr::null_mut();
    // SAFETY: a buffer in a heap the CPU may map; it stays mapped while
    // it lives.
    unsafe { resource.Map(0, None, Some(&mut at))? };
    Ok(at.cast())
}

fn fence(device: &ID3D12Device) -> windows::core::Result<ID3D12Fence> {
    // SAFETY: plain creation.
    unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }
}

/// Whether `fence` reached `value` within `ms`.
fn reached(fence: &ID3D12Fence, value: u64, ms: u32) -> bool {
    // SAFETY: an event of our own, closed here.
    unsafe {
        if fence.GetCompletedValue() >= value {
            return true;
        }
        let Ok(event) = CreateEventW(None, false, false, None) else { return false };
        let reached = fence.SetEventOnCompletion(value, event).is_ok() && WaitForSingleObject(event, ms).0 == 0;
        let _ = windows::Win32::Foundation::CloseHandle(event);
        reached
    }
}

/// A list of its own, recorded and closed; the allocator must live until
/// the list has run.
fn record(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE, f: impl FnOnce(&ID3D12GraphicsCommandList)) -> windows::core::Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
    // SAFETY: plain creation; the list is recorded once and closed.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None)?;
        f(&list);
        list.Close()?;
        Ok((allocator, list))
    }
}

fn execute(queue: &ID3D12CommandQueue, list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
    // SAFETY: a closed list of ours.
    unsafe { queue.ExecuteCommandLists(&[Some(list.cast()?)]) };
    Ok(())
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|w| u32::from_ne_bytes([w[0], w[1], w[2], w[3]])).collect()
}

/// The bytes of `count` words `j ^ seed`, as the store program writes them.
fn pattern(count: usize, seed: u32) -> Vec<u8> {
    (0..count as u32).flat_map(|j| (j ^ seed).to_ne_bytes()).collect()
}

fn yes(ok: bool, otherwise: &str) -> String {
    if ok { "yes".to_owned() } else { format!("no: {otherwise}") }
}

fn rate(bytes: usize, ms: f64, clock: &str) -> String {
    format!("{ms:.3} ms {clock} for {} KiB, {:.1} GB/s", bytes >> 10, bytes as f64 / (ms.max(1e-6) * 1e6))
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn feature<T: Default>(device: &ID3D12Device, which: D3D12_FEATURE) -> Option<T> {
    let mut data = T::default();
    // SAFETY: a plain query that fills a structure of its own size.
    unsafe { device.CheckFeatureSupport(which, (&raw mut data).cast(), size_of::<T>() as u32) }.ok().map(|()| data)
}

fn last_error() -> u32 {
    // SAFETY: a plain query of this thread's last error.
    unsafe { windows_sys::Win32::Foundation::GetLastError() }
}

/// The adapter's name and driver version, whether it is the software
/// adapter, and its own memory's budget.
fn adapter(device: &ID3D12Device) -> (String, bool, u64) {
    // SAFETY: plain DXGI queries about the device's own adapter.
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return ("?".to_owned(), false, 0) };
        let Ok(adapter) = factory.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()) else { return ("?".to_owned(), false, 0) };
        let Ok(desc) = adapter.GetDesc1() else { return ("?".to_owned(), false, 0) };
        let name = String::from_utf16_lossy(&desc.Description);
        let version = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).map_or("?".to_owned(), |v| {
            let v = v as u64;
            format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xffff, (v >> 16) & 0xffff, v & 0xffff)
        });
        let mut memory = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let budget = adapter.cast::<IDXGIAdapter3>().and_then(|a| a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut memory)).map_or(0, |()| memory.Budget);
        let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
        (format!("{}, driver {version}, {} MiB of its own memory budgeted", name.trim_end_matches('\0'), budget >> 20), software, budget)
    }
}

/// Memory a subject's buffer shows; released after the buffer and heap,
/// which come first among the subject's fields.
enum Memory {
    None,
    Alloc(*mut u8),
    /// The section's handle and a view of all of it.
    Section(usize, *mut u8),
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: memory of the subject's own, which nothing uses any more.
        unsafe {
            match *self {
                Memory::None => {}
                Memory::Alloc(base) => {
                    mem::VirtualFree(base.cast(), 0, mem::MEM_RELEASE);
                }
                Memory::Section(handle, view) => {
                    if !view.is_null() {
                        mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view.cast() });
                    }
                    windows_sys::Win32::Foundation::CloseHandle(handle as _);
                }
            }
        }
    }
}

/// The control's staging: an UPLOAD and a READBACK buffer, mapped.
struct Staging {
    up: ID3D12Resource,
    up_at: *mut u8,
    back: ID3D12Resource,
    back_at: *mut u8,
}

/// One candidate's buffer of `data + 2 * K64` bytes: the data, then 64 KiB
/// for constants, then 64 KiB of small regions (indirect arguments and the
/// witnesses, a page each). `cpu` is where the guest would store and load.
struct Subject {
    buffer: ID3D12Resource,
    staging: Option<Staging>,
    _heap: Option<ID3D12Heap>,
    gpu: u64,
    cpu: *mut u8,
    memory: Memory,
}

impl Subject {
    fn new(buffer: ID3D12Resource, heap: Option<ID3D12Heap>, cpu: *mut u8, staging: Option<Staging>, memory: Memory) -> Subject {
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Subject { buffer, staging, _heap: heap, gpu, cpu, memory }
    }

    /// The control uploads what the CPU stored; a shared candidate has
    /// nothing to do.
    fn publish(&self, rig: &mut Rig, from: usize, len: usize) -> windows::core::Result<()> {
        let Some(st) = &self.staging else { return Ok(()) };
        // SAFETY: both mappings hold the subject's bytes.
        unsafe { std::ptr::copy_nonoverlapping(self.cpu.add(from), st.up_at.add(from), len) };
        // SAFETY: two live buffers, the range inside both.
        rig.run(|l| unsafe { l.CopyBufferRegion(&self.buffer, from as u64, &st.up, from as u64, len as u64) })
    }

    /// The control reads back what the GPU stored.
    fn deliver(&self, rig: &mut Rig, from: usize, len: usize) -> windows::core::Result<()> {
        let Some(st) = &self.staging else { return Ok(()) };
        // SAFETY: two live buffers, the range inside both.
        rig.run(|l| unsafe { l.CopyBufferRegion(&st.back, from as u64, &self.buffer, from as u64, len as u64) })?;
        // SAFETY: both mappings hold the subject's bytes.
        unsafe { std::ptr::copy_nonoverlapping(st.back_at.add(from), self.cpu.add(from), len) };
        Ok(())
    }
}

struct Cx {
    device: ID3D12Device,
    rig: Rig,
    clock: Clock,
    info: Option<ID3D12InfoQueue>,
    p: Programs,
    dispatch: ID3D12CommandSignature,
    data: usize,
    card: bool,
    lines: Vec<String>,
    cells: Vec<Vec<Option<Cell>>>,
}

impl Cx {
    /// What the debug layer said since the last call, warnings and worse.
    fn said(&self) -> String {
        let Some(queue) = &self.info else { return "no debug layer".to_owned() };
        let (mut first, mut count) = (None, 0);
        // SAFETY: each message is read into a buffer of the size the queue
        // reports, then the queue is emptied.
        unsafe {
            for i in 0..queue.GetNumStoredMessages() {
                let mut size = 0;
                if queue.GetMessage(i, None, &mut size).is_err() || size == 0 {
                    continue;
                }
                let mut buffer = vec![0u64; size.div_ceil(8)];
                let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if queue.GetMessage(i, Some(message), &mut size).is_ok() {
                    let m = &*message;
                    if m.Severity.0 > D3D12_MESSAGE_SEVERITY_WARNING.0 {
                        continue;
                    }
                    count += 1;
                    if first.is_none() {
                        let text = String::from_utf8_lossy(std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength));
                        let kind = if m.Severity.0 == D3D12_MESSAGE_SEVERITY_WARNING.0 { "warning" } else { "ERROR" };
                        first = Some(format!("layer {kind} {}: {}", m.ID.0, text.trim_end_matches('\0')));
                    }
                }
            }
            queue.ClearStoredMessages();
        }
        match first {
            None => "layer silent".to_owned(),
            Some(text) if count > 1 => format!("{text} (and {} more)", count - 1),
            Some(text) => text,
        }
    }

    fn put(&mut self, use_: usize, col: usize, answer: Answer) {
        let legal = self.said();
        let (works, cost) = answer.unwrap_or_else(|e| (format!("failed: {}", hr::<()>(&Err(e))), "-".to_owned()));
        self.cells[use_][col] = Some(Cell { legal, works, cost });
    }

    fn small(&self) -> usize {
        self.data + K64
    }
}

/// Runs the matrix on `device` with `data` bytes per use (a multiple of
/// 64 KiB). On a `card` it warms the clocks first and also tries heaps of
/// gigabytes.
pub(crate) fn matrix(device: &ID3D12Device, data: usize, card: bool) -> Matrix {
    let started = Instant::now();
    let cells = vec![vec![None; CANDIDATES.len()]; USES.len()];
    let setup = || -> windows::core::Result<(Rig, Clock, Programs, ID3D12CommandSignature)> {
        let rig = Rig::new(device)?;
        let clock = clock(&rig)?;
        let p = programs(device)?;
        let arg = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &arg, NodeMask: 0 };
        let mut sig: Option<ID3D12CommandSignature> = None;
        // SAFETY: a one-argument signature that changes no root argument.
        unsafe { device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut sig)? };
        Ok((rig, clock, p, sig.ok_or_else(windows::core::Error::empty)?))
    };
    let (rig, clock, p, dispatch) = match setup() {
        Ok(parts) => parts,
        Err(e) => return Matrix { lines: vec![format!("no matrix: {}", hr::<()>(&Err(e)))], cells },
    };
    let info = device.cast::<ID3D12InfoQueue>().ok();
    let mut cx = Cx { device: device.clone(), rig, clock, info, p, dispatch, data, card, lines: Vec::new(), cells };
    let (name, _, _) = adapter(device);
    if card && let Err(e) = warm(&mut cx.rig) {
        cx.lines.push(format!("warm-up failed: {}", hr::<()>(&Err(e))));
    }
    cx.lines.push(format!("adapter: {name}"));
    features(&mut cx);
    // SAFETY: memory of the probe's own, made and released inside.
    unsafe { provenance(&mut cx) };
    for col in 0..CANDIDATES.len() {
        // SAFETY (the block): each subject's memory is its own and lives
        // until it is dropped here, after its last use.
        unsafe {
            let made = subject(&cx, col);
            let legal = cx.said();
            match made {
                Err(why) => {
                    for row in cx.cells.iter_mut() {
                        row[col] = Some(Cell { legal: legal.clone(), works: format!("refused: {why}"), cost: "-".to_owned() });
                    }
                    cx.lines.push(format!("{}: refused: {why}; {legal}", CANDIDATES[col]));
                    continue;
                }
                Ok(mut s) => {
                    uses(&mut cx, col, &s);
                    costs(&mut cx, col, &s);
                    if col != COPIES {
                        witnesses(&mut cx, col, &s);
                    }
                    let answer = decommit(&mut cx, col, &mut s);
                    cx.put(10, col, answer);
                    drop(s);
                    let answer = heaps(&mut cx, col);
                    cx.put(LARGEST, col, answer);
                }
            }
            if let Err(e) = cx.device.GetDeviceRemovedReason() {
                cx.lines.push(format!("THE DEVICE WAS REMOVED during {}: {}; the rest is not run", CANDIDATES[col], e.message()));
                break;
            }
        }
    }
    let shared = Matrix { lines: Vec::new(), cells: cx.cells.clone() }.loads_shared();
    cx.lines.push(format!(
        "VERDICT: the GPU loads from a shared view (vertex, index, constants and shader resource all right) through: {}",
        if shared.is_empty() { "none".to_owned() } else { shared.join(", ") }
    ));
    cx.lines.push(format!("the matrix took {:.1} s", started.elapsed().as_secs_f64()));
    Matrix { lines: cx.lines, cells: cx.cells }
}

fn features(cx: &mut Cx) {
    let d = &cx.device;
    let b = |v: Option<bool>| v.map_or("?".to_owned(), |v| v.to_string());
    let existing = feature::<D3D12_FEATURE_DATA_EXISTING_HEAPS>(d, D3D12_FEATURE_EXISTING_HEAPS).map(|f| f.Supported.as_bool());
    let arch = feature::<D3D12_FEATURE_DATA_ARCHITECTURE1>(d, D3D12_FEATURE_ARCHITECTURE1);
    let o16 = feature::<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(d, D3D12_FEATURE_D3D12_OPTIONS16).map(|f| f.GPUUploadHeapSupported.as_bool());
    let options = feature::<D3D12_FEATURE_DATA_D3D12_OPTIONS>(d, D3D12_FEATURE_D3D12_OPTIONS);
    let va = feature::<D3D12_FEATURE_DATA_GPU_VIRTUAL_ADDRESS_SUPPORT>(d, D3D12_FEATURE_GPU_VIRTUAL_ADDRESS_SUPPORT);
    cx.lines.push(format!(
        "features: EXISTING_HEAPS.Supported {}; UMA {}, CacheCoherentUMA {}; OPTIONS16.GPUUploadHeapSupported {}; resource heap tier {}; \
         GPU address bits per resource {}, per process {}; ID3D12Device3 {}, ID3D12Device13 {}",
        b(existing),
        b(arch.as_ref().map(|a| a.UMA.as_bool())),
        b(arch.as_ref().map(|a| a.CacheCoherentUMA.as_bool())),
        b(o16),
        options.as_ref().map_or("?".to_owned(), |o| o.ResourceHeapTier.0.to_string()),
        va.as_ref().map_or("?".to_owned(), |v| v.MaxGPUVirtualAddressBitsPerResource.to_string()),
        va.as_ref().map_or("?".to_owned(), |v| v.MaxGPUVirtualAddressBitsPerProcess.to_string()),
        d.cast::<ID3D12Device3>().is_ok(),
        d.cast::<ID3D12Device13>().is_ok(),
    ));
    let said = cx.said();
    cx.lines.push(format!("features: {said}"));
}

/// What the openings take of an allocation: its base, its extent, its
/// alignment.
unsafe fn provenance(cx: &mut Cx) {
    // SAFETY (the whole function): the allocation below, 8 pages of
    // 64 KiB, the first four committed.
    unsafe {
        let base = mem::VirtualAlloc(std::ptr::null(), 8 * K64, mem::MEM_RESERVE, mem::PAGE_NOACCESS) as usize;
        if base == 0 || mem::VirtualAlloc(base as *const c_void, 4 * K64, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null() {
            cx.lines.push("provenance: no memory to try with".to_owned());
            return;
        }
        let tries = [
            ("Address on the allocation's base, half of it only reserved", From::Region(base)),
            ("Address on the allocation's second page", From::Region(base + K64)),
            ("Address1 on its four committed pages", From::Part(base, 4 * K64)),
            ("Address1 on a part starting 4 KiB into a page", From::Part(base + 4096, K64)),
            ("Address1 on a part of 4 KiB", From::Part(base, 4096)),
            ("Address1 on a part running into reserved pages", From::Part(base + 2 * K64, 4 * K64)),
        ];
        for (what, from) in tries {
            let opened = open(&cx.device, from);
            let desc = opened.as_ref().map(|h| format!(" ({})", describe(h))).unwrap_or_default();
            let said = cx.said();
            cx.lines.push(format!("provenance: {what}: {}{desc}; {said}", hr(&opened)));
        }
        mem::VirtualFree(base as *mut c_void, 0, mem::MEM_RELEASE);
    }
}

/// The candidate's buffer and the memory it shows, or why it was refused.
unsafe fn subject(cx: &Cx, col: usize) -> Result<Subject, String> {
    let bytes = cx.data + 2 * K64;
    let device = &cx.device;
    let refused = |what: &str, e: windows::core::Error| format!("{what}: {}", hr::<()>(&Err(e)));
    let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    // SAFETY (the whole function): memory made here and handed to the
    // subject, which frees it after its buffer.
    unsafe {
        match col {
            ADDRESS | PART => {
                // A part has a page of the allocation on either side.
                let margin = if col == PART { K64 } else { 0 };
                let base = mem::VirtualAlloc(std::ptr::null(), bytes + 2 * margin, mem::MEM_RESERVE | mem::MEM_COMMIT | MEM_WRITE_WATCH, mem::PAGE_READWRITE).cast::<u8>();
                if base.is_null() {
                    return Err(format!("VirtualAlloc: error {}", last_error()));
                }
                let memory = Memory::Alloc(base);
                let cpu = base.add(margin);
                let from = if col == PART { From::Part(cpu as usize, bytes) } else { From::Region(base as usize) };
                let heap = open(device, from).map_err(|e| refused("opening", e))?;
                let buffer = place(device, &heap, 0, bytes as u64).map_err(|e| refused("placing a buffer", e))?;
                Ok(Subject::new(buffer, Some(heap), cpu, None, memory))
            }
            SECTION => {
                let invalid = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
                let handle = mem::CreateFileMappingW(invalid, std::ptr::null(), mem::PAGE_READWRITE | mem::SEC_COMMIT, (bytes as u64 >> 32) as u32, bytes as u32, std::ptr::null());
                if handle.is_null() {
                    return Err(format!("CreateFileMappingW: error {}", last_error()));
                }
                let view = mem::MapViewOfFile(handle, mem::FILE_MAP_WRITE, 0, 0, bytes).Value.cast::<u8>();
                let memory = Memory::Section(handle as usize, view);
                if view.is_null() {
                    return Err(format!("MapViewOfFile: error {}", last_error()));
                }
                let heap = open(device, From::Section(handle as usize)).map_err(|e| refused("opening", e))?;
                let buffer = place(device, &heap, 0, bytes as u64).map_err(|e| refused("placing a buffer", e))?;
                Ok(Subject::new(buffer, Some(heap), view, None, memory))
            }
            CUSTOM | UPLOAD => {
                let heap = if col == CUSTOM {
                    D3D12_HEAP_PROPERTIES {
                        Type: D3D12_HEAP_TYPE_CUSTOM,
                        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                        ..Default::default()
                    }
                } else {
                    D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_GPU_UPLOAD, ..Default::default() }
                };
                let supported = feature::<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(device, D3D12_FEATURE_D3D12_OPTIONS16).is_some_and(|f| f.GPUUploadHeapSupported.as_bool());
                let what = if col == CUSTOM { "CreateCommittedResource".to_owned() } else { format!("GPUUploadHeapSupported {supported}; CreateCommittedResource") };
                let buffer = made(device, &heap, bytes, uav, D3D12_RESOURCE_STATE_COMMON).map_err(|e| refused(&what, e))?;
                let cpu = mapped(&buffer).map_err(|e| refused("Map", e))?;
                Ok(Subject::new(buffer, None, cpu, None, Memory::None))
            }
            _ => {
                let base = mem::VirtualAlloc(std::ptr::null(), bytes, mem::MEM_RESERVE | mem::MEM_COMMIT, mem::PAGE_READWRITE).cast::<u8>();
                if base.is_null() {
                    return Err(format!("VirtualAlloc: error {}", last_error()));
                }
                let memory = Memory::Alloc(base);
                let buffer = vram(device, bytes).map_err(|e| refused("the card's buffer", e))?;
                let props = |kind| D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                let up = made(device, &props(D3D12_HEAP_TYPE_UPLOAD), bytes, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ).map_err(|e| refused("UPLOAD", e))?;
                let back = made(device, &props(D3D12_HEAP_TYPE_READBACK), bytes, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST).map_err(|e| refused("READBACK", e))?;
                let up_at = mapped(&up).map_err(|e| refused("Map", e))?;
                let back_at = mapped(&back).map_err(|e| refused("Map", e))?;
                Ok(Subject::new(buffer, None, base, Some(Staging { up, up_at, back, back_at }), memory))
            }
        }
    }
}

/// Root state of a point draw with nothing rasterized.
unsafe fn draw_state(l: &ID3D12GraphicsCommandList, p: &Program, out: u64) {
    // SAFETY: an open list; the program and the view outlive its run.
    unsafe {
        l.SetGraphicsRootSignature(&p.root);
        l.SetPipelineState(&p.pso);
        l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_POINTLIST);
        l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1.0, Height: 1.0, MaxDepth: 1.0, ..Default::default() }]);
        l.RSSetScissorRects(&[RECT { left: 0, top: 0, right: 1, bottom: 1 }]);
        l.SetGraphicsRootUnorderedAccessView(0, out);
    }
}

/// The store program over `bytes` at `gpu`.
unsafe fn store_pass(l: &ID3D12GraphicsCommandList, p: &Program, gpu: u64, bytes: usize, seed: u32, bump: u32) {
    // SAFETY: an open list; the program and the buffer outlive its run.
    unsafe {
        l.SetComputeRootSignature(&p.root);
        l.SetPipelineState(&p.pso);
        l.SetComputeRoot32BitConstants(0, 2, [seed, bump].as_ptr().cast(), 0);
        l.SetComputeRootUnorderedAccessView(1, gpu);
        l.Dispatch((bytes / 1024).max(1) as u32, 1, 1);
    }
}

/// The copy program from `src` to `out`, `bytes` of each.
unsafe fn copy_pass(l: &ID3D12GraphicsCommandList, p: &Program, src: u64, out: u64, bytes: usize) {
    // SAFETY: an open list; the program and the buffers outlive its run.
    unsafe {
        l.SetComputeRootSignature(&p.root);
        l.SetPipelineState(&p.pso);
        l.SetComputeRootShaderResourceView(0, src);
        l.SetComputeRootUnorderedAccessView(1, out);
        l.Dispatch((bytes / 1024).max(1) as u32, 1, 1);
    }
}

/// Rows 0 to 9 for one candidate.
unsafe fn uses(cx: &mut Cx, col: usize, s: &Subject) {
    let rows: [unsafe fn(&mut Cx, &Subject) -> Answer; 10] =
        [vertex, index, constants, resource, copy_source, copy_destination, unordered_store, indirect, cpu_load, second_queue];
    for (row, answer) in rows.into_iter().enumerate() {
        // SAFETY: each row keeps its CPU accesses inside the subject's
        // bytes and its buffers alive through the runs that use them.
        let answer = unsafe { answer(cx, s) };
        cx.put(row, col, answer);
    }
}

unsafe fn vertex(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        fill(s.cpu, n, 11);
        s.publish(&mut cx.rig, 0, n)?;
        let out = vram(&cx.device, n)?;
        let view = D3D12_VERTEX_BUFFER_VIEW { BufferLocation: s.gpu, SizeInBytes: n as u32, StrideInBytes: 16 };
        let p = &cx.p.vertex;
        let ms = timed(&mut cx.rig, &cx.clock, |l| {
            draw_state(l, p, out.GetGPUVirtualAddress());
            l.IASetVertexBuffers(0, Some(&[view]));
            l.DrawInstanced((n / 16) as u32, 1, 0, 0);
        })?;
        let got = cx.rig.fetch(&out, 0, n)?;
        Ok((yes(same(s.cpu, &got), "the vertex shader saw other bytes"), rate(n, ms, "GPU")))
    }
}

/// Indices 2i + 1: each vertex marks its own word, the even words stay 0.
unsafe fn index(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    let count = n / 8;
    // SAFETY (the whole function): the subject's first `n / 2` bytes.
    unsafe {
        let index = s.cpu.cast::<u32>();
        for i in 0..count {
            index.add(i).write((2 * i + 1) as u32);
        }
        s.publish(&mut cx.rig, 0, count * 4)?;
        let out = vram(&cx.device, n)?;
        let view = D3D12_INDEX_BUFFER_VIEW { BufferLocation: s.gpu, SizeInBytes: (count * 4) as u32, Format: DXGI_FORMAT_R32_UINT };
        let p = &cx.p.index;
        let ms = timed(&mut cx.rig, &cx.clock, |l| {
            draw_state(l, p, out.GetGPUVirtualAddress());
            l.IASetIndexBuffer(Some(&view));
            l.DrawIndexedInstanced(count as u32, 1, 0, 0, 0);
        })?;
        let got = words(&cx.rig.fetch(&out, 0, n)?);
        let right = (0..count).all(|i| got[2 * i + 1] == (2 * i + 2) as u32 && got[2 * i] == 0);
        Ok((yes(right, "the vertices run were not the indices stored"), rate(count * 4, ms, "GPU")))
    }
}

/// A root constant buffer view of the 64 KiB after the data.
unsafe fn constants(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    // SAFETY (the whole function): the subject's constants region.
    unsafe {
        fill(s.cpu.add(n), K64, 13);
        s.publish(&mut cx.rig, n, K64)?;
        let out = vram(&cx.device, K64)?;
        let p = &cx.p.constants;
        let ms = timed(&mut cx.rig, &cx.clock, |l| {
            l.SetComputeRootSignature(&p.root);
            l.SetPipelineState(&p.pso);
            l.SetComputeRootConstantBufferView(0, s.gpu + n as u64);
            l.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
            l.Dispatch(64, 1, 1);
        })?;
        let got = cx.rig.fetch(&out, 0, K64)?;
        Ok((yes(same(s.cpu.add(n), &got), "the constants were other bytes"), rate(K64, ms, "GPU")))
    }
}

/// A root shader resource view: the content detector's way in.
unsafe fn resource(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        fill(s.cpu, n, 17);
        s.publish(&mut cx.rig, 0, n)?;
        let out = vram(&cx.device, n)?;
        let p = &cx.p.copy;
        let ms = timed(&mut cx.rig, &cx.clock, |l| copy_pass(l, p, s.gpu, out.GetGPUVirtualAddress(), n))?;
        let got = cx.rig.fetch(&out, 0, n)?;
        Ok((yes(same(s.cpu, &got), "the shader read other bytes"), rate(n, ms, "GPU")))
    }
}

unsafe fn copy_source(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        fill(s.cpu, n, 19);
        s.publish(&mut cx.rig, 0, n)?;
        let out = vram(&cx.device, n)?;
        let ms = timed(&mut cx.rig, &cx.clock, |l| l.CopyBufferRegion(&out, 0, &s.buffer, 0, n as u64))?;
        let got = cx.rig.fetch(&out, 0, n)?;
        Ok((yes(same(s.cpu, &got), "the copy carried other bytes"), rate(n, ms, "GPU")))
    }
}

unsafe fn copy_destination(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        let src = vram(&cx.device, n)?;
        let bytes: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_mul(7) ^ 0x3c).collect();
        cx.rig.store(&src, 0, &bytes)?;
        let ms = timed(&mut cx.rig, &cx.clock, |l| l.CopyBufferRegion(&s.buffer, 0, &src, 0, n as u64))?;
        s.deliver(&mut cx.rig, 0, n)?;
        Ok((yes(same(s.cpu, &bytes), "the CPU loaded other bytes"), rate(n, ms, "GPU")))
    }
}

unsafe fn unordered_store(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    let seed = 0x5eed_0006;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        let p = &cx.p.store;
        let ms = timed(&mut cx.rig, &cx.clock, |l| store_pass(l, p, s.gpu, n, seed, 0))?;
        s.deliver(&mut cx.rig, 0, n)?;
        Ok((yes(same(s.cpu, &pattern(n / 4, seed)), "the CPU loaded other bytes"), rate(n, ms, "GPU")))
    }
}

/// Five groups dispatched from arguments the CPU stored.
unsafe fn indirect(cx: &mut Cx, s: &Subject) -> Answer {
    let small = cx.small();
    // SAFETY (the whole function): the first small region's 12 bytes.
    unsafe {
        s.cpu.add(small).cast::<[u32; 3]>().write([5, 1, 1]);
        s.publish(&mut cx.rig, small, 12)?;
        let out = vram(&cx.device, 4096)?;
        let (p, sig) = (&cx.p.mark, &cx.dispatch);
        let ms = timed(&mut cx.rig, &cx.clock, |l| {
            l.ResourceBarrier(&[transition(&s.buffer, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT)]);
            l.SetComputeRootSignature(&p.root);
            l.SetPipelineState(&p.pso);
            l.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
            l.ExecuteIndirect(sig, 1, &s.buffer, small as u64, None::<&ID3D12Resource>, 0);
            l.ResourceBarrier(&[transition(&s.buffer, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_COMMON)]);
        })?;
        let got = words(&cx.rig.fetch(&out, 0, 32)?);
        Ok((yes(got == [1, 2, 3, 4, 5, 0, 0, 0], &format!("groups marked {got:?}")), format!("{ms:.3} ms GPU")))
    }
}

unsafe fn cpu_load(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    let seed = 0x5eed_0008;
    // SAFETY (the whole function): the subject's first `n` bytes.
    unsafe {
        let p = &cx.p.store;
        cx.rig.run(|l| store_pass(l, p, s.gpu, n, seed, 0))?;
        let want = pattern(n / 4, seed);
        let (mut right, mut ms) = (true, f64::MAX);
        for _ in 0..3 {
            let t = Instant::now();
            s.deliver(&mut cx.rig, 0, n)?;
            right &= same(s.cpu, &want);
            ms = ms.min(ms_since(t));
        }
        let clock = if s.staging.is_some() { "CPU, with the readback copy" } else { "CPU" };
        Ok((yes(right, "the CPU loaded other bytes"), rate(n, ms, clock)))
    }
}

/// Queue A stores, signals, then waits on a gate only the CPU opens; a
/// copy queue waits for A's signal and copies the bytes out while A is
/// still blocked.
unsafe fn second_queue(cx: &mut Cx, s: &Subject) -> Answer {
    let n = cx.data;
    let seed = 0x5eed_0009;
    let device = &cx.device;
    // SAFETY (the whole function): queues, lists and fences of our own;
    // the gate is always opened and A waited for before anything is freed.
    unsafe {
        let back = cx.rig.committed(D3D12_HEAP_TYPE_READBACK, n as u64, D3D12_RESOURCE_STATE_COPY_DEST)?;
        let copy_queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() })?;
        let p = &cx.p.store;
        let (_a, store) = record(device, D3D12_COMMAND_LIST_TYPE_DIRECT, |l| store_pass(l, p, s.gpu, n, seed, 0))?;
        let (_b, copy) = record(device, D3D12_COMMAND_LIST_TYPE_COPY, |l| l.CopyBufferRegion(&back, 0, &s.buffer, 0, n as u64))?;
        let (gate, step, took) = (fence(device)?, fence(device)?, fence(device)?);
        let queue = &cx.rig.queue;
        execute(queue, &store)?;
        queue.Signal(&step, 1)?;
        queue.Wait(&gate, 1)?;
        queue.Signal(&step, 2)?;
        copy_queue.Wait(&step, 1)?;
        execute(&copy_queue, &copy)?;
        copy_queue.Signal(&took, 1)?;
        // The copy alone: from A's signal, polled, to the copy's.
        let begun = Instant::now();
        while step.GetCompletedValue() < 1 && ms_since(begun) < 10_000.0 {
            std::hint::spin_loop();
        }
        let t = Instant::now();
        let copied = reached(&took, 1, 10_000);
        let ms = ms_since(t);
        let blocked = step.GetCompletedValue() == 1;
        gate.Signal(1)?;
        let released = reached(&step, 2, 10_000);
        let at = mapped(&back)?;
        let right = copied && same(at, &pattern(n / 4, seed));
        Ok((
            yes(right && blocked && released, &format!("copied {copied}, the bytes right {right}, A still waiting then {blocked}, A ran on {released}")),
            rate(n, ms, "wall for the copy"),
        ))
    }
}

/// The guest's decommit and recommit inside the memory the GPU reaches,
/// or what stands for it.
unsafe fn decommit(cx: &mut Cx, col: usize, s: &mut Subject) -> Answer {
    let t = Instant::now();
    // SAFETY (the whole function): pages of the subject's own memory.
    unsafe {
        match col {
            ADDRESS | PART | COPIES => {
                let page = s.cpu.add(K64);
                let mut old = 0;
                let guarded = mem::VirtualProtect(page.cast(), K64, mem::PAGE_READONLY, &mut old) != 0;
                let guard_error = last_error();
                if guarded {
                    mem::VirtualProtect(page.cast(), K64, old, &mut old);
                }
                let gone = mem::VirtualFree(page.cast(), K64, mem::MEM_DECOMMIT) != 0;
                let error = last_error();
                let mut text = if gone {
                    let back = !mem::VirtualAlloc(page.cast(), K64, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null();
                    fill(page, K64, 29);
                    s.publish(&mut cx.rig, K64, K64)?;
                    let got = cx.rig.fetch(&s.buffer, K64 as u64, K64)?;
                    let seen = back && same(page, &got);
                    format!("yes: decommitted and recommitted; the GPU then sees the new page {seen}")
                } else {
                    format!("no: VirtualFree(MEM_DECOMMIT) inside fails with error {error}")
                };
                text.push_str(&if guarded { "; VirtualProtect allowed".to_owned() } else { format!("; VirtualProtect fails with error {guard_error}") });
                if col == PART {
                    let outside = s.cpu.sub(K64);
                    let gone = mem::VirtualFree(outside.cast(), K64, mem::MEM_DECOMMIT) != 0;
                    let error = last_error();
                    text.push_str(&format!("; a page of the allocation outside the part decommits {gone}{}", if gone { String::new() } else { format!(" (error {error})") }));
                }
                if col == COPIES {
                    text.push_str("; the card's copy is separate and goes stale until the next upload");
                }
                Ok((text, format!("{:.3} ms CPU", ms_since(t))))
            }
            SECTION => {
                let Memory::Section(handle, view) = s.memory else { return Ok(("not a section".to_owned(), "-".to_owned())) };
                let unmapped = mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view.cast() }) != 0;
                // Not `s.memory = ...`: dropping the old value closes the
                // section's handle.
                let set_view = |s: &mut Subject, at: *mut u8| {
                    if let Memory::Section(_, view) = &mut s.memory {
                        *view = at;
                    }
                };
                set_view(s, std::ptr::null_mut());
                let unmap_ms = ms_since(t);
                let seed = 0x5eed_000a;
                let p = &cx.p.store;
                cx.rig.run(|l| store_pass(l, p, s.gpu, K64, seed, 0))?;
                let t = Instant::now();
                let bytes = cx.data + 2 * K64;
                let new = mem::MapViewOfFile(handle as _, mem::FILE_MAP_WRITE, 0, 0, bytes).Value.cast::<u8>();
                let map_ms = ms_since(t);
                if new.is_null() {
                    return Ok((format!("no: the view mapped again fails with error {}", last_error()), "-".to_owned()));
                }
                set_view(s, new);
                s.cpu = new;
                let gpu_seen = same(new, &pattern(K64 / 4, seed));
                fill(new, K64, 31);
                let got = cx.rig.fetch(&s.buffer, 0, K64)?;
                let cpu_seen = same(new, &got);
                Ok((
                    yes(unmapped && gpu_seen && cpu_seen, &format!("unmapped {unmapped}, the GPU's store with no view shows in the new view {gpu_seen}, the GPU reads the new view's stores {cpu_seen}"))
                        + "; the section's pages cannot be decommitted, the guest's decommit is the view's unmapping",
                    format!("{unmap_ms:.3} ms to unmap, {map_ms:.3} ms to map again, CPU"),
                ))
            }
            _ => {
                fill(s.cpu, K64, 37);
                let pageable: ID3D12Pageable = s.buffer.cast()?;
                let t = Instant::now();
                cx.device.Evict(&[Some(pageable.clone())])?;
                cx.device.MakeResident(&[Some(pageable)])?;
                let ms = ms_since(t);
                let got = cx.rig.fetch(&s.buffer, 0, K64)?;
                Ok((
                    yes(same(s.cpu, &got), "the bytes did not survive") + "; no decommit of its own: the pages are the runtime's (Map supplies the address), Evict and MakeResident stand for it",
                    format!("{ms:.3} ms CPU for Evict and MakeResident"),
                ))
            }
        }
    }
}

/// The largest heap that opens, doubling from 1 GiB, within a cap of what
/// this PC can spare at the moment.
unsafe fn heaps(cx: &mut Cx, col: usize) -> Answer {
    if !cx.card {
        return Ok(("not tried here (the software adapter)".to_owned(), "-".to_owned()));
    }
    let mut status = windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX {
        dwLength: size_of::<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized structure of our own.
    unsafe { windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut status) };
    let (_, _, budget) = adapter(&cx.device);
    let gib = 1u64 << 30;
    // Opening from an address locks the pages; a section locks nothing
    // but is charged in full against the commit limit.
    let cap = match col {
        SECTION => (status.ullAvailPageFile / 2).min(16 * gib),
        COPIES => (budget / 2).min(4 * gib),
        _ => (status.ullAvailPhys / 4).min(4 * gib),
    };
    let device = cx.device.clone();
    let mib = |size: u64| format!("{} MiB", size >> 20);
    let mut best: Option<(u64, f64)> = None;
    let mut stop = String::new();
    let mut tries: Vec<u64> = [1, 2, 4, 8, 16].map(|g| g * gib).to_vec();
    let mut i = 0;
    while i < tries.len() {
        let size = tries[i];
        i += 1;
        if size > cap {
            stop = format!("{} is over this run's cap of {}", mib(size), mib(cap));
            break;
        }
        let t = Instant::now();
        // SAFETY: memory made, opened and released inside.
        let tried = unsafe { try_heap(&device, col, size as usize) };
        let ms = ms_since(t);
        let said = cx.said();
        match tried {
            Ok(()) => best = Some((size, ms)),
            Err(why) => {
                stop.push_str(&format!("{} refused: {why}; {said}. ", mib(size)));
                // A limit just under a power of two: one page less, once.
                if size.is_power_of_two() && size > gib {
                    tries = vec![size - K64 as u64];
                    i = 0;
                    continue;
                }
                break;
            }
        }
    }
    let cost = best.map_or("-".to_owned(), |(size, ms)| format!("{ms:.0} ms to open and place {}", mib(size)));
    Ok((format!("{} with a buffer over all of it; {}", best.map_or("none".to_owned(), |(size, _)| mib(size)), stop.trim_end()), cost))
}

unsafe fn try_heap(device: &ID3D12Device, col: usize, size: usize) -> Result<(), String> {
    let why = |e: windows::core::Error| hr::<()>(&Err(e));
    // SAFETY (the whole function): the memory is made and released here,
    // after the heap and buffer opened on it.
    unsafe {
        match col {
            ADDRESS | PART => {
                let base = mem::VirtualAlloc(std::ptr::null(), size, mem::MEM_RESERVE | mem::MEM_COMMIT, mem::PAGE_READWRITE);
                if base.is_null() {
                    return Err(format!("VirtualAlloc: error {}", last_error()));
                }
                let from = if col == PART { From::Part(base as usize, size) } else { From::Region(base as usize) };
                let placed = open(device, from).and_then(|heap| place(device, &heap, 0, size as u64).map(|b| (heap, b)));
                let result = placed.map(|_| ()).map_err(why);
                mem::VirtualFree(base, 0, mem::MEM_RELEASE);
                result
            }
            SECTION => {
                let invalid = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
                let handle = mem::CreateFileMappingW(invalid, std::ptr::null(), mem::PAGE_READWRITE | mem::SEC_COMMIT, (size as u64 >> 32) as u32, size as u32, std::ptr::null());
                if handle.is_null() {
                    return Err(format!("CreateFileMappingW: error {}", last_error()));
                }
                let result = open(device, From::Section(handle as usize)).and_then(|heap| place(device, &heap, 0, size as u64)).map(|_| ()).map_err(why);
                windows_sys::Win32::Foundation::CloseHandle(handle);
                result
            }
            CUSTOM | COPIES => {
                let properties = if col == CUSTOM {
                    D3D12_HEAP_PROPERTIES {
                        Type: D3D12_HEAP_TYPE_CUSTOM,
                        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                        ..Default::default()
                    }
                } else {
                    D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }
                };
                let desc = D3D12_HEAP_DESC { SizeInBytes: size as u64, Properties: properties, Alignment: 0, Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS };
                let mut heap: Option<ID3D12Heap> = None;
                device.CreateHeap(&desc, &mut heap).map_err(why)?;
                let heap = heap.ok_or("no heap")?;
                let mut buffer: Option<ID3D12Resource> = None;
                device
                    .CreatePlacedResource(&heap, 0, &buffer_desc(size as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), D3D12_RESOURCE_STATE_COMMON, None, &mut buffer)
                    .map_err(why)
            }
            _ => Err("not a candidate with a heap".to_owned()),
        }
    }
}

/// Sequential CPU stores, sequential CPU loads and dependent CPU loads (a
/// chase through 64-byte nodes in a random cycle) over `len` bytes at `at`.
unsafe fn cpu_cost(at: *mut u8, len: usize) -> String {
    // SAFETY (the whole function): `len` bytes of the caller's at `at`.
    unsafe {
        let mut best = f64::MAX;
        for k in 0..3u8 {
            let t = Instant::now();
            std::ptr::write_bytes(at, k, len);
            best = best.min(ms_since(t));
        }
        // Sequential loads of what was just stored: a decoder reading its
        // own output.
        let mut read = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            let sum = std::slice::from_raw_parts(at.cast::<u64>(), len / 8).iter().fold(0u64, |a, &w| a.wrapping_add(w));
            std::hint::black_box(sum);
            read = read.min(ms_since(t));
        }
        let nodes = len / 64;
        let mut order: Vec<usize> = (0..nodes).collect();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for i in (1..nodes).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            order.swap(i, (x % (i as u64 + 1)) as usize);
        }
        for w in 0..nodes {
            at.add(order[w] * 64).cast::<u64>().write_volatile(order[(w + 1) % nodes] as u64);
        }
        let steps = nodes.min(100_000);
        let t = Instant::now();
        let mut i = order[0];
        for _ in 0..steps {
            i = at.add(i * 64).cast::<u64>().read_volatile() as usize;
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / steps as f64;
        std::hint::black_box(i);
        let gbps = |ms: f64| len as f64 / (ms.max(1e-6) * 1e6);
        format!("sequential CPU stores {:.1} GB/s, sequential CPU loads {:.1} GB/s, dependent CPU loads {ns:.0} ns each", gbps(best), gbps(read))
    }
}

/// One full handoff of `len` bytes, best of five, in microseconds: the CPU
/// stores, the GPU loads and stores each word, the CPU loads. The control
/// records its upload, the work and its readback in one list.
unsafe fn handoff(cx: &mut Cx, s: &Subject, len: usize) -> windows::core::Result<(f64, bool)> {
    let p = &cx.p.store;
    let (mut best, mut right) = (f64::MAX, true);
    // SAFETY (the whole function): `len` bytes of the subject's.
    unsafe {
        for k in 1..=5u8 {
            let want: Vec<u8> = (0..len / 4).flat_map(|_| (u32::from_ne_bytes([k; 4]) + 1).to_ne_bytes()).collect();
            let t = Instant::now();
            std::ptr::write_bytes(s.cpu, k, len);
            if let Some(st) = &s.staging {
                std::ptr::copy_nonoverlapping(s.cpu, st.up_at, len);
            }
            cx.rig.run(|l| {
                if let Some(st) = &s.staging {
                    l.CopyBufferRegion(&s.buffer, 0, &st.up, 0, len as u64);
                    l.ResourceBarrier(&[transition(&s.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                }
                store_pass(l, p, s.gpu, len, 0, 1);
                if let Some(st) = &s.staging {
                    l.ResourceBarrier(&[transition(&s.buffer, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    l.CopyBufferRegion(&st.back, 0, &s.buffer, 0, len as u64);
                }
            })?;
            if let Some(st) = &s.staging {
                std::ptr::copy_nonoverlapping(st.back_at, s.cpu, len);
            }
            right &= same(s.cpu, &want);
            best = best.min(t.elapsed().as_secs_f64() * 1e6);
        }
    }
    Ok((best, right))
}

/// Repeated GPU loads of the same bytes, against one copy into the card's
/// memory. The control's bytes across the bus are its UPLOAD buffer.
unsafe fn repeated(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let n = cx.data;
    // SAFETY (the whole function): live buffers of `n` bytes or more.
    unsafe {
        let from = s.staging.as_ref().map_or(&s.buffer, |st| &st.up);
        let from_gpu = from.GetGPUVirtualAddress();
        let card = vram(&cx.device, n)?;
        let out_buffer = vram(&cx.device, n)?;
        let out = out_buffer.GetGPUVirtualAddress();
        let p = &cx.p.copy;
        let first = timed(&mut cx.rig, &cx.clock, |l| copy_pass(l, p, from_gpu, out, n))?;
        let again = timed(&mut cx.rig, &cx.clock, |l| copy_pass(l, p, from_gpu, out, n))?;
        let copy = timed(&mut cx.rig, &cx.clock, |l| l.CopyBufferRegion(&card, 0, from, 0, n as u64))?;
        let local = timed(&mut cx.rig, &cx.clock, |l| copy_pass(l, p, card.GetGPUVirtualAddress(), out, n))?;
        let passes = if first > local { format!("{:.1}", copy / (first - local)) } else { "never".to_owned() };
        Ok(format!(
            "repeated GPU loads of {} KiB: a pass over the shared bytes {first:.3} ms, again {again:.3} ms; one copy into the card's memory {copy:.3} ms, \
             then {local:.3} ms a pass: the copy pays for itself after {passes} passes",
            n >> 10
        ))
    }
}

unsafe fn costs(cx: &mut Cx, col: usize, s: &Subject) {
    let name = CANDIDATES[col];
    // SAFETY (the whole function): the subject's bytes and buffers.
    unsafe {
        for len in [K64, cx.data] {
            let line = match handoff(cx, s, len) {
                Ok((us, right)) => format!("{name}: cost, one full handoff of {} KiB (CPU store, GPU load and store, CPU load): {us:.0} us, best of five; bytes right {right}", len >> 10),
                Err(e) => format!("{name}: cost, one full handoff: failed: {}", hr::<()>(&Err(e))),
            };
            cx.lines.push(line);
        }
        let line = repeated(cx, s).unwrap_or_else(|e| format!("repeated GPU loads failed: {}", hr::<()>(&Err(e))));
        cx.lines.push(format!("{name}: cost, {line}"));
        let line = shapes(cx, s).unwrap_or_else(|e| format!("stores by shape failed: {}", hr::<()>(&Err(e))));
        cx.lines.push(format!("{name}: cost, {line}"));
        let mut text = format!("the guest's view: {}", cpu_cost(s.cpu, cx.data));
        if let Some(st) = &s.staging {
            text.push_str(&format!("; its UPLOAD buffer (write-combined): {}; its READBACK buffer: {}", cpu_cost(st.up_at, cx.data), cpu_cost(st.back_at, cx.data)));
        }
        cx.lines.push(format!("{name}: cost, {text}"));
        let said = cx.said();
        cx.lines.push(format!("{name}: costs: {said}"));
    }
}

/// Shader stores into the subject by the shape of each thread's store, on
/// at most 4 MiB so that no dispatch nears the driver's two seconds.
unsafe fn shapes(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let n = cx.data.min(4 << 20);
    let p = &cx.p.shapes;
    let mut text = Vec::new();
    for (shape, bytes) in [(0u32, 4usize), (1, 16), (2, 64)] {
        // SAFETY: an open list; the program and the subject outlive its run.
        let ms = timed(&mut cx.rig, &cx.clock, |l| unsafe {
            l.SetComputeRootSignature(&p.root);
            l.SetPipelineState(&p.pso);
            l.SetComputeRoot32BitConstants(0, 1, [shape].as_ptr().cast(), 0);
            l.SetComputeRootUnorderedAccessView(1, s.gpu);
            l.Dispatch((n / bytes / 64) as u32, 1, 1);
        })?;
        text.push(format!("{bytes} B a thread {}", rate(n, ms, "GPU")));
    }
    Ok(format!("shader stores by shape: {}", text.join("; ")))
}

/// A one-thread witness program at byte `at` of the subject.
fn witness_list(cx: &Cx, p: &Program, s: &Subject, constants: [u32; 4]) -> windows::core::Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
    record(&cx.device, D3D12_COMMAND_LIST_TYPE_DIRECT, |l| {
        // SAFETY: an open list; the program and the subject outlive its run.
        unsafe {
            l.SetComputeRootSignature(&p.root);
            l.SetPipelineState(&p.pso);
            l.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.SetComputeRootUnorderedAccessView(1, s.gpu);
            l.Dispatch(1, 1, 1);
        }
    })
}

/// Word `i` of the witness page at byte `at` of the subject.
fn word(s: &Subject, at: usize, i: usize) -> *mut u32 {
    s.cpu.wrapping_add(at + 4 * i).cast()
}

unsafe fn read(s: &Subject, at: usize, count: usize) -> Vec<u32> {
    // SAFETY: words of the subject's small regions.
    (0..count).map(|i| unsafe { word(s, at, i).read_volatile() }).collect()
}

unsafe fn zero(s: &Subject, at: usize, count: usize) {
    // SAFETY: words of the subject's small regions.
    (0..count).for_each(|i| unsafe { word(s, at, i).write_volatile(0) });
}

/// W1 to W4, W6 and W5 (`docs/unified-memory-tests.md`) on one
/// shared candidate, each on its own page of the small regions.
unsafe fn witnesses(cx: &mut Cx, col: usize, s: &Subject) {
    let name = CANDIDATES[col];
    let all: [unsafe fn(&mut Cx, &Subject) -> windows::core::Result<String>; 5] = [w1, w2, w3, w4, w6];
    for witness in all {
        // SAFETY: each witness touches only its own page of the subject and
        // waits for its dispatch before its list is freed.
        match unsafe { witness(cx, s) } {
            Ok(text) if text.is_empty() => {}
            Ok(text) => cx.lines.push(format!("{name}: {text}")),
            Err(e) => cx.lines.push(format!("{name}: a witness failed: {}", hr::<()>(&Err(e)))),
        }
    }
    // SAFETY: as above.
    for line in unsafe { w5(cx, s) } {
        cx.lines.push(format!("{name}: {line}"));
    }
    let said = cx.said();
    cx.lines.push(format!("{name}: witnesses: {said}"));
}

unsafe fn w1(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let at = cx.small() + 4096;
    // SAFETY (the whole function): the W1 page; the dispatch is waited for.
    unsafe {
        zero(s, at, 17);
        let (_a, list) = witness_list(cx, &cx.p.w1, s, [at as u32, 1 << 20, 0, 0])?;
        let done = fence(&cx.device)?;
        let t = Instant::now();
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Signal(&done, 1)?;
        let mut during = 0;
        for ms in [1.0, 2.0, 3.0] {
            while ms_since(t) < ms {
                std::hint::spin_loop();
            }
            word(s, at, 4).write_volatile(1);
            during += usize::from(done.GetCompletedValue() < 1);
        }
        let finished = reached(&done, 1, 10_000);
        let got = read(s, at, 5);
        Ok(format!(
            "W1 (the GPU increments words 1 to 4 of one page while the CPU stores word 5): all five hold {}, words {got:?}; \
             {during} of the CPU's three stores came while the dispatch ran; it ended {finished}",
            got == [1; 5]
        ))
    }
}

unsafe fn w2(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let at = cx.small() + 8192;
    // SAFETY (the whole function): the W2 page; the gate is always opened
    // and the dispatch waited for.
    unsafe {
        zero(s, at, 17);
        let (_a, list) = witness_list(cx, &cx.p.w1, s, [at as u32, 0, 0, 0])?;
        let (gate, done) = (fence(&cx.device)?, fence(&cx.device)?);
        cx.rig.queue.Wait(&gate, 1)?;
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Signal(&done, 1)?;
        word(s, at, 4).write_volatile(1);
        gate.Signal(1)?;
        let finished = reached(&done, 1, 10_000);
        let got = read(s, at, 5);
        Ok(format!("W2 (W1 gated on a CPU signal): completes {finished}; all five hold {}, words {got:?}", got == [1; 5]))
    }
}

unsafe fn w3(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let at = cx.small() + 12288;
    // SAFETY (the whole function): as in `w2`, on the W3 page.
    unsafe {
        zero(s, at, 2);
        let (_a, list) = witness_list(cx, &cx.p.w3, s, [at as u32, 0, 0, 0])?;
        let (gate, done) = (fence(&cx.device)?, fence(&cx.device)?);
        cx.rig.queue.Wait(&gate, 1)?;
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Signal(&done, 1)?;
        word(s, at, 0).write_volatile(1);
        gate.Signal(1)?;
        let finished = reached(&done, 1, 10_000);
        let got = read(s, at, 2);
        Ok(format!("W3 (the CPU stores x = 1 after submission, before the gate): completes {finished}; (x, y) = ({}, {}), required (0, 1)", got[0], got[1]))
    }
}

unsafe fn w4(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let at = cx.small() + 16384;
    // SAFETY (the whole function): as in `w2`, on the W4 page; the CPU's
    // poll is bounded and the gate opened whatever it saw.
    unsafe {
        zero(s, at, 2);
        let (_a, list) = witness_list(cx, &cx.p.w4, s, [at as u32, 0, 0, 0])?;
        let (gate, done) = (fence(&cx.device)?, fence(&cx.device)?);
        let t = Instant::now();
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Wait(&gate, 1)?;
        cx.rig.queue.Signal(&done, 1)?;
        let mut seen = None;
        while ms_since(t) < 2000.0 {
            if word(s, at, 1).read_volatile() == 1 {
                seen = Some((t.elapsed().as_secs_f64() * 1e6, word(s, at, 0).read_volatile()));
                break;
            }
            std::hint::spin_loop();
        }
        gate.Signal(1)?;
        let finished = reached(&done, 1, 10_000);
        Ok(match seen {
            Some((us, payload)) => format!(
                "W4 (a dispatch stores a payload and a flag, then its queue waits on the CPU): the flag seen with no fence after {us:.0} us, \
                 the payload with it {}; completes {finished}",
                payload == 2
            ),
            None => format!("W4: the flag NOT seen within 2 s while the queue waited (the guest would deadlock); completes {finished} once released"),
        })
    }
}

/// W6 needs two views of one section; the other candidates have one
/// address for their bytes and say nothing.
unsafe fn w6(cx: &mut Cx, s: &Subject) -> windows::core::Result<String> {
    let Memory::Section(handle, _) = s.memory else { return Ok(String::new()) };
    let small = cx.small();
    let page = 24576;
    let at = small + page;
    // SAFETY (the whole function): the W6 page through the subject's view
    // and a second view of the same section offset, unmapped here.
    unsafe {
        let other = mem::MapViewOfFile(handle as _, mem::FILE_MAP_WRITE, (small as u64 >> 32) as u32, small as u32, K64).Value.cast::<u8>();
        if other.is_null() {
            return Ok(format!("W6: a second view fails with error {}", last_error()));
        }
        word(s, at, 0).write_volatile(1);
        word(s, at, 1).write_volatile(0);
        let (_a, list) = witness_list(cx, &cx.p.w3, s, [at as u32, 0, 0, 0])?;
        let done = fence(&cx.device)?;
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Signal(&done, 1)?;
        let finished = reached(&done, 1, 10_000);
        let b = other.add(page).cast::<u32>();
        let got = (b.read_volatile(), b.add(1).read_volatile());
        mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: other.cast() });
        Ok(format!("W6 (stored through view A, the GPU's result loaded through view B): completes {finished}; B sees (x, y) = ({}, {}), required (0, 1)", got.0, got.1))
    }
}

/// W5, bounded: a dispatch stores a payload and a flag, then polls an
/// acknowledgement word; the CPU polls the flag and stores the
/// acknowledgement. Recorded, not judged. Each kind of poll first runs
/// 1024 polls that nothing acknowledges, timed; its bound is then set so
/// that a whole run takes about 100 ms, between 1024 polls and the
/// shader's own 4194304.
unsafe fn w5(cx: &mut Cx, s: &Subject) -> Vec<String> {
    let at = cx.small() + 20480;
    let mut lines = Vec::new();
    // SAFETY (the whole function): the W5 page; each dispatch is waited for.
    unsafe {
        for atomic in [false, true] {
            zero(s, at, 4);
            let p = &cx.p.w5;
            let calibration = timed(&mut cx.rig, &cx.clock, |l| {
                l.SetComputeRootSignature(&p.root);
                l.SetPipelineState(&p.pso);
                l.SetComputeRoot32BitConstants(0, 4, [at as u32, 1024, u32::from(atomic), 0].as_ptr().cast(), 0);
                l.SetComputeRootUnorderedAccessView(1, s.gpu);
                l.Dispatch(1, 1, 1);
            });
            let per = match calibration {
                Ok(ms) => ms / 1024.0,
                Err(e) => {
                    lines.push(format!("W5: the calibration failed: {}", hr::<()>(&Err(e))));
                    break;
                }
            };
            let bound = ((100.0 / per.max(1e-9)) as u64).clamp(1024, 1 << 22) as u32;
            let line = w5_run(cx, s, at, bound, atomic).unwrap_or_else(|e| format!("failed: {}", hr::<()>(&Err(e))));
            lines.push(format!("W5 ({} polls, {:.0} ns each, bound {bound}): {line}", if atomic { "atomic" } else { "coherent-load" }, per * 1e6));
        }
    }
    lines
}

unsafe fn w5_run(cx: &mut Cx, s: &Subject, at: usize, bound: u32, atomic: bool) -> windows::core::Result<String> {
    // SAFETY (the whole function): as in `w5`; the CPU's poll is bounded.
    unsafe {
        zero(s, at, 4);
        let (_a, list) = witness_list(cx, &cx.p.w5, s, [at as u32, bound, u32::from(atomic), 0])?;
        let done = fence(&cx.device)?;
        let t = Instant::now();
        execute(&cx.rig.queue, &list)?;
        cx.rig.queue.Signal(&done, 1)?;
        let mut seen = None;
        while ms_since(t) < 2000.0 {
            if word(s, at, 1).read_volatile() == 1 {
                let running = done.GetCompletedValue() < 1;
                seen = Some((t.elapsed().as_secs_f64() * 1e6, running, word(s, at, 0).read_volatile() == 2));
                word(s, at, 2).write_volatile(1);
                break;
            }
            if done.GetCompletedValue() >= 1 {
                break;
            }
            std::hint::spin_loop();
        }
        let finished = reached(&done, 1, 10_000);
        let ended = ms_since(t);
        let poll = word(s, at, 3).read_volatile();
        let cpu = match seen {
            Some((us, true, payload)) => format!("the CPU saw the flag while the dispatch ran, {us:.0} us after submission, the payload with it {payload}"),
            Some((us, false, payload)) => format!("the CPU saw the flag only after the dispatch ended ({us:.0} us), the payload with it {payload}"),
            None => "the CPU never saw the flag".to_owned(),
        };
        let gpu = if poll == u32::MAX { format!("the GPU did not see the acknowledgement in {bound} polls") } else { format!("the GPU saw the acknowledgement at poll {poll}") };
        Ok(format!("{cpu}; {gpu}; ended {finished} after {ended:.1} ms"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The matrix on the software adapter: every cell answered, the
    /// control right in every use, and the section read in place.
    #[test]
    fn warp_matrix_answers_every_cell_and_the_control_works() {
        let Some(device) = super::super::tests::warp() else { return };
        if device.cast::<ID3D12Device13>().is_err() {
            return;
        }
        let m = matrix(&device, 4 * K64, false);
        for line in &m.lines {
            eprintln!("matrix: {line}");
        }
        for (u, row) in m.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let cell = cell.as_ref().unwrap_or_else(|| panic!("{} / {} unanswered", USES[u], CANDIDATES[c]));
                eprintln!("cell | {} | {} | {} | {} | {}", USES[u], CANDIDATES[c], cell.legal, cell.works, cell.cost);
            }
        }
        for u in 0..LARGEST {
            let cell = m.cells[u][COPIES].as_ref().unwrap();
            assert!(cell.works.starts_with("yes"), "the control, {}: {}", USES[u], cell.works);
        }
        assert!(m.loads_shared().contains(&CANDIDATES[SECTION]), "{:?}", m.loads_shared());
    }

    /// The machine-wide mutex `VictoryGpu`, which a script that runs the title
    /// or the test suite can take so that one process uses the card at a time;
    /// held by this thread while it lives.
    #[cfg(feature = "diagnostics")]
    struct GpuTurn(windows_sys::Win32::Foundation::HANDLE);

    #[cfg(feature = "diagnostics")]
    impl GpuTurn {
        fn take(minutes: u32) -> Option<GpuTurn> {
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let name: Vec<u16> = "VictoryGpu".encode_utf16().chain([0]).collect();
            // SAFETY: a named mutex of the machine's sessions; the name
            // outlives the call.
            unsafe {
                let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                if mutex.is_null() {
                    return None;
                }
                // Held, or abandoned by a holder that died.
                match WaitForSingleObject(mutex, minutes * 60_000) {
                    0 | 0x80 => Some(GpuTurn(mutex)),
                    _ => {
                        windows_sys::Win32::Foundation::CloseHandle(mutex);
                        None
                    }
                }
            }
        }
    }

    #[cfg(feature = "diagnostics")]
    impl Drop for GpuTurn {
        fn drop(&mut self) {
            // SAFETY: the mutex this thread holds.
            unsafe {
                windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }

    /// The matrix on the default adapter, the card. Not run unless
    /// `VICTORY_INPLACE_TEST_CARD` is 1 (with the D3D12 debug layer, for
    /// the legal column) or 2 (without it, for the costs). Takes the GPU
    /// mutex first; run it alone, not beside a run of the title.
    #[cfg(feature = "diagnostics")]
    #[test]
    fn card_matrix() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        let level = std::env::var("VICTORY_INPLACE_TEST_CARD").ok().and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(0);
        if level == 0 {
            return;
        }
        let Some(_turn) = GpuTurn::take(10) else {
            eprintln!("the GPU stayed busy for 10 minutes (mutex VictoryGpu): not run");
            return;
        };
        // SAFETY: the debug layer is enabled before any device of this
        // process is made; then the default adapter's device.
        let device = unsafe {
            if level == 1 {
                let mut layer: Option<ID3D12Debug> = None;
                if D3D12GetDebugInterface(&mut layer).is_err() || layer.is_none() {
                    eprintln!("no D3D12 debug layer (Windows optional feature \"Graphics Tools\"): not run");
                    return;
                }
                layer.iter().for_each(|l| l.EnableDebugLayer());
            }
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("the default adapter's device");
            device.expect("a device")
        };
        let (name, software, _) = adapter(&device);
        if software {
            eprintln!("the default adapter is the software adapter ({name}): not run");
            return;
        }
        let m = matrix(&device, 16 << 20, true);
        for line in &m.lines {
            eprintln!("matrix: {line}");
        }
        for (u, row) in m.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some(cell) = cell {
                    eprintln!("cell | {} | {} | {} | {} | {}", USES[u], CANDIDATES[c], cell.legal, cell.works, cell.cost);
                }
            }
        }
    }
}
