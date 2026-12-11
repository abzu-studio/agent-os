-- NVIDIA GPU on NVIDIA's driver (detected, scripts/hardware).

-- When it drives the screens (no integrated GPU beside it, see gpu-hybrid.lua):
-- VA-API video decode on NVIDIA, and NVIDIA's GLX for X11 apps.
if not aos_hybrid then
    hl.env("LIBVA_DRIVER_NAME", "nvidia")
    hl.env("__GLX_VENDOR_LIBRARY_NAME", "nvidia")
end

-- 12 GB shader cache (default 1 GB) so vkd3d-proton's pipelines aren't evicted
-- and recompiled mid-game (stutter).
hl.env("__GL_SHADER_DISK_CACHE_SIZE", "12000000000")
-- Workaround for the Xid 109 GPU hang in some D3D12 games
-- (NVIDIA/open-gpu-kernel-modules#1628).
hl.env("VKD3D_DISABLE_EXTENSIONS", "VK_NV_raw_access_chains")
