-- NVIDIA GPU (detected): settings for games on the proprietary/open driver.

-- 12 GB shader cache (default 1 GB) so vkd3d-proton's pipelines aren't evicted
-- and recompiled mid-game (stutter).
hl.env("__GL_SHADER_DISK_CACHE_SIZE", "12000000000")
-- Workaround for the Xid 109 GPU hang in some D3D12 games
-- (NVIDIA/open-gpu-kernel-modules#1628).
hl.env("VKD3D_DISABLE_EXTENSIONS", "VK_NV_raw_access_chains")
