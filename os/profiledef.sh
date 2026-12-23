#!/usr/bin/env bash
# shellcheck disable=SC2034
# Perfil de archiso de Liminal OS. Se construye con os/build.sh.
iso_name=liminal-os
iso_label="LIMINAL_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
iso_publisher='Liminal OS <https://github.com/neronapier/hyperland-liminal>'
iso_application='Liminal OS, based on Arch Linux'
iso_version="$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y.%m.%d)"
install_dir=liminal
bootmodes=(bios.syslinux uefi.grub)
pacman_conf=pacman.conf
airootfs_image_type=squashfs
# zstd: ocupa algo más que xz, pero arranca e instala varias veces más rápido.
airootfs_image_tool_options=(-comp zstd -Xcompression-level 19 -b 1M)
file_permissions=(
  [/etc/initcpio/install/kms-live]=0:0:755
  [/etc/shadow]=0:0:400
  [/etc/sudoers.d]=0:0:750
  [/etc/sudoers.d/live]=0:0:440
  [/root]=0:0:750
  [/root/customize_airootfs.sh]=0:0:755
)
