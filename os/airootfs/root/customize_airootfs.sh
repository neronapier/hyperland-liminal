#!/usr/bin/env bash
# Lo ejecuta mkarchiso dentro del sistema de la ISO, y luego lo borra.
set -euo pipefail

# De Arch es un enlace que pertenece a «filesystem»: no puede ir en airootfs.
rm -f /etc/os-release
cat > /etc/os-release <<'EOF'
NAME="Liminal OS"
PRETTY_NAME="Liminal OS"
ID=liminal
ID_LIKE=arch
BUILD_ID=rolling
ANSI_COLOR="38;2;190;202;184"
HOME_URL="https://liminal.mi-aula.com/"
DOCUMENTATION_URL="https://github.com/neronapier/hyperland-liminal"
SUPPORT_URL="https://github.com/neronapier/hyperland-liminal/issues"
BUG_REPORT_URL="https://github.com/neronapier/hyperland-liminal/issues"
LOGO=archlinux-logo
EOF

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

# La sesión viva: abre el instalador en vez de la bienvenida de Umbra y no se bloquea ni se suspende a mitad.
# Va en la carpeta de «liminal», que el sistema instalado no conserva.
home=/home/liminal
mkdir -p "$home"/.config/{hypr/custom,illogical-impulse} "$home"/.local/{state/quickshell/user,share/applications}
touch "$home/.local/state/quickshell/user/first_run.txt"
cat > "$home/.config/hypr/hypridle.conf" <<'IDLE'
general {
    before_sleep_cmd = true
}
listener {
    timeout = 1200
    on-timeout = hyprctl dispatch 'hl.dsp.dpms({ action = "disable" })'
    on-resume = hyprctl dispatch 'hl.dsp.dpms({ action = "enable" })'
}
IDLE
cat > "$home/.config/hypr/custom/execs.lua" <<'EXECS'
hl.on("hyprland.start", function ()
    hl.exec_cmd("liminal wallpaper $HOME/.config/quickshell/ii/assets/images/liminal_wallpaper.jpg")
    hl.exec_cmd("qs -p $HOME/.config/quickshell/ii/instalador.qml")
end)
EXECS
# El dock aparece al cerrar la ventana, con el instalador el primero.
cat > "$home/.config/illogical-impulse/config.json" <<'CONFIG'
{"dock": {"enable": true, "hoverToReveal": false, "monochromeIcons": false, "pinnedApps": ["liminal-setup", "firefox", "org.kde.dolphin", "kitty"]}}
CONFIG
cat > "$home/.local/share/applications/liminal-setup.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Install Liminal OS
Name[es]=Instalar Liminal OS
Comment=Install this system on the computer
Comment[es]=Instala este sistema en el equipo
Exec=qs -n -p /home/liminal/.config/quickshell/ii/instalador.qml
Icon=system-software-install
Keywords=install;setup;instalar;instalador;
Categories=System;
DESKTOP
chown -R liminal: "$home"
