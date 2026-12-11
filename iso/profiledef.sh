#!/usr/bin/env bash
# The Agent OS installer image: an archiso profile, built by scripts/iso.
# shellcheck disable=SC2034
iso_name="agent-os"
iso_label="AGENT_OS_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
iso_publisher="Agent OS <https://github.com/abzu-studio/agent-os>"
iso_application="Agent OS installer"
iso_version="$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y.%m.%d)"
install_dir="aos"
bootmodes=('bios.syslinux' 'uefi.systemd-boot')
pacman_conf="pacman.conf"
airootfs_image_type="erofs"
airootfs_image_tool_options=('-zlzma,109' -E 'ztailpacking')
file_permissions=(
  ["/etc/shadow"]="0:0:400"
  ["/root"]="0:0:750"
  ["/usr/local/bin/agent-os-installer"]="0:0:755"
  ["/usr/local/bin/aosinstall"]="0:0:755"
  # mkarchiso copies files as 644: the scripts the installer runs (install-os, hardware).
  ["/usr/share/agent-os/scripts/"]="0:0:755"
)
