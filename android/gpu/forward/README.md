# Android-Linux GPU forwarding

Adapted from the GPU-forwarding design and code of
[Droidloom](https://github.com/denialwm/droidloom) at commit
`e5746b5f399f56400b50ef8250396c2a86cbbc8f`, integrated into Android-Linux as
its own native graphics acceleration path.

- `protocol/` — shared-memory ring/record transport and forwarding protocol.
- `server/` — `droidlinux-gpu-server`, which replays guest Vulkan calls on the
  host Vulkan driver.
- `vulkan/` — `vulkan.droidlinux.so`, the guest Vulkan ICD that forwards to the
  host server.
- `LICENSE` — GNU GPL v3.0-or-later, retained from the adapted source.

Android-Linux integration:

- The guest ICD maps the gralloc handle/metadata page produced by
  `android/graphics/common.h` and the allocator/mapper HALs.
- The socket defaults to `/tmp/droidlinux-gpu.sock` and honours
  `DROIDLINUX_GPU_SOCKET` and `DROIDLINUX_GPU_RENDER_NODE`.
- The host server selects NVIDIA, AMD, or Intel through the host render node
  and Vulkan PCI bus info.
