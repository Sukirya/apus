# apus-gpu

## Boundaries

- Owns display-list primitives (`DrawCmd`, `TextRun`, `Rect`, `Color`, `PhysicalSize`, `ScaleFactor`), the persistent zero-dependency worker pool (`pool::parallel_chunks_mut`), and the optional platform-native compute coprocessor (`ComputeBackend`, `effects::ImageEffect`).
- Zero external Cargo dependencies and no graphics pipeline or swapchain backend. Never depends on `apus-platform`, `apus-text`, `apus-style`, or `apus-layout`.
- Platform compute runtimes load dynamically at runtime (`d3d11.dll` + `d3dcompiler_47.dll` for Windows DirectCompute, `Metal.framework` for macOS) and return `None` when unavailable so callers fall back to CPU transparently. The Metal backend currently loads the framework but returns `ComputeError` from its dispatch methods, so effects run on CPU there.

## Invariants

- `ComputeBackend` accelerates compute-dense 2D effects (rounded box shadow, separable Gaussian blur, bilinear image scaling) only when an effect's workload exceeds its `ImageEffect::gpu_threshold()`; every effect has an exact CPU reference implementation with <= 1 LSB channel parity.
- Workgroup dimensions degrade gracefully via `WorkgroupSize::choose` (16x16 -> 8x16 -> 8x8).
- `DirectComputeBackend` destroys all D3D11 views, buffers, shaders, context, and device before unloading `d3dcompiler_47.dll` and `d3d11.dll`.

## Verification

```bash
cargo test -p apus-gpu
```
