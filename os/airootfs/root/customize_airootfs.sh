#!/usr/bin/env bash
# Lo ejecuta mkarchiso dentro del sistema de la ISO, y luego lo borra.
set -euo pipefail

sed -i 's/^#\(\(en_US\|es_ES\|es_MX\|es_PE\)\.UTF-8\)/\1/' /etc/locale.gen
locale-gen
# Sin hora local, systemd-firstboot se para a preguntar en cada arranque.
ln -sf /usr/share/zoneinfo/UTC /etc/localtime
passwd -l root
systemctl enable NetworkManager bluetooth sddm pacman-init qemu-guest-agent
systemctl set-default graphical.target

# El de Arch viene con todos los servidores comentados.
cat > /etc/pacman.d/mirrorlist <<'EOF'
Server = https://geo.mirror.pkgbuild.com/$repo/os/$arch
Server = https://fastly.mirror.pkgbuild.com/$repo/os/$arch
EOF

getent group i2c >/dev/null || groupadd -r i2c
useradd -m -s /usr/bin/fish -G wheel,video,input,i2c liminal
passwd -d liminal
echo i2c-dev > /etc/modules-load.d/i2c-dev.conf
# Aquí no hay systemd en marcha: los servicios se activan a mano.
runuser -u liminal -- env HOME=/home/liminal USER=liminal XDG_RUNTIME_DIR=/tmp dbus-run-session liminal install --force
systemctl --global enable ydotool
