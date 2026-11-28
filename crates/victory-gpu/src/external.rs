//! Host objects for PC libraries the title's calls are redirected to (the
//! FidelityFX upscaler of the PC, `VICTORY_FSR_DLL`). The title holds our
//! console objects; a PC library needs the host device, the host command
//! list the title's list records onto, and the host textures behind the
//! title's.
//!
//! From our tree (Neptune 3299da40, "The Series S upscaler redirected to a
//! PC FidelityFX DLL", from a patch received for DexNom Runtime), with the
//! catching up of written-down lists (`VICTORY_THIN`) of that tree.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;

use crate::object::This;

/// The host `ID3D12Device` (no reference taken), if there is a host GPU.
pub fn host_device() -> Option<*mut c_void> {
    crate::host::host().map(|h| windows::core::Interface::as_raw(&h.device))
}

/// Whether `object` is the device the title created.
pub fn is_title_device(object: *const c_void) -> bool {
    std::ptr::eq(object, (&raw const crate::device::DEVICE).cast())
}

/// Whether `object` is a command list of ours.
pub fn is_title_list(object: *const c_void) -> bool {
    crate::list::is_list(object.cast())
}

/// Whether `object` is a live title texture.
pub fn is_title_texture(object: *const c_void) -> bool {
    crate::resource::is_texture(object.cast())
}

/// One title list's host list, open for a PC library to record onto.
pub struct Pass<'a> {
    list: &'a crate::host::HostList,
}

impl Pass<'_> {
    /// The host `ID3D12GraphicsCommandList` (no reference taken).
    pub fn command_list(&self) -> *mut c_void {
        windows::core::Interface::as_raw(&self.list.list)
    }

    /// The host texture behind title texture `texture`, moved to the host
    /// resource state `state` (a D3D12 state, as the library will see it)
    /// on this list; `write` if the library writes it. `None` if the title
    /// has no texture there or the host refuses it.
    pub fn texture(&mut self, texture: *const c_void, state: u32, write: bool) -> Option<*mut c_void> {
        let title: This = texture.cast();
        if !crate::resource::is_texture(title) {
            return None;
        }
        let host = crate::resource::host_resource(title)?;
        // What the title fills itself is uploaded first, as for a copy.
        if !write && crate::texture::title_written(host) {
            crate::texture::upload(self.list, title, host);
        }
        // Depth textures shaders also write: what they wrote, first.
        self.list.twin_use(title, false, write);
        crate::list::ensure_state(self.list, title, state);
        if write && crate::texture::title_written(host) {
            crate::texture::host_written(title);
        }
        Some(windows::core::Interface::as_raw(host))
    }
}

/// Runs `f` with title list `list`'s host list; afterwards the title's
/// bindings are set again on it (the library set its own). `false` if
/// `list` is not a list of ours with a host list.
pub fn record(list: *const c_void, f: impl FnOnce(&mut Pass)) -> bool {
    crate::list::with_host(list.cast(), |host, state| {
        f(&mut Pass { list: host });
        state.after_external(host);
    })
}

/// A title texture's host copy, moved to the host resource `state` in
/// `list`, and the state it is in: `state` without the bits the host copy
/// cannot take (`host::legal_state`). The list holds the texture until it is
/// reset. `None` for a buffer. (Host work recorded in a title list in place of
/// a console call: DLSS in place of the title's FidelityFX, `crate::streamline`.)
pub(crate) fn host_texture(
    list: &crate::host::HostList,
    resource: This,
    state: u32,
) -> Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, u32)> {
    let texture = crate::resource::host_resource(resource)?.clone();
    crate::list::ensure_state(list, resource, state);
    let state = crate::host::legal_state(&texture, state);
    Some((texture, state))
}

/// Prepares a title-authored input with the alias, upload and depth twin
/// rules a compute shader's resource view has.
pub(crate) fn prepare_input(list: &crate::host::HostList, resource: This) -> Option<()> {
    let texture = crate::resource::host_resource(resource)?;
    let aliased = crate::resource::alias_of(resource).is_some_and(|source| crate::texture::alias(list, resource, source));
    if !aliased && crate::texture::title_written(texture) {
        crate::texture::upload_from(list, resource, 0);
    }
    list.twin_use(resource, false, false);
    Some(())
}

/// The library wrote `resource` on the host: its contents are there, not in
/// title memory.
pub(crate) fn output_written(resource: This) {
    crate::texture::host_written(resource);
}

/// Sends what the title submitted and settles it, before a library lets go
/// of resources the GPU may still use.
pub(crate) fn finish_submitted() {
    crate::queue::before_sync();
    crate::host::settle_for_fence();
}
