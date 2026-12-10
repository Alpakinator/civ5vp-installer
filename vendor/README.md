# Crates carried here

## wgpu-hal 30.0.1, one line changed

`wgpu-hal/` is wgpu-hal 30.0.1 exactly as crates.io publishes it, with one change in
`src/dx12/adapter.rs`: on Intel Iris Xe, `heap_create_not_zeroed` is off.

Why: on Iris Xe, Direct3D 12 leaves out the 4x4 blocks of a new texture whose texels are all
(0, 0, 0, 0) when the texture's memory was created with `D3D12_HEAP_FLAG_CREATE_NOT_ZEROED`, and
shows what that memory held before. wgpu turns suballocation off on Iris Xe for this
(issue 3552), but still creates the committed textures not zeroed, so the bug came back
(issue 10651, open as of 2026-12-10). A player with Iris Xe saw red squares in the corner fans
and around the round icons (2026-12-10). The issue's reporter tested this same line on Iris Xe:
hundreds of bad textures in 1500 became none.

Check that nothing else differs from the published crate:

    diff -r ~/.cargo/registry/src/index.crates.io-*/wgpu-hal-30.0.1 vendor/wgpu-hal

Drop this folder, and the `[patch.crates-io]` entry and the `exclude` in the root
`Cargo.toml`, once a wgpu-hal release has the fix (https://github.com/gfx-rs/wgpu/issues/10651)
and eframe brings it.
