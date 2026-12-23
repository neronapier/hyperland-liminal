#!/usr/bin/env bash
# Lo ejecuta mkarchiso dentro del sistema de la ISO, y luego lo borra.
set -euo pipefail

sed -i 's/^#\(\(en_US\|es_ES\|es_MX\|es_PE\)\.UTF-8\)/\1/' /etc/locale.gen
locale-gen
# Sin hora local, systemd-firstboot se para a preguntar en cada arranque.
ln -sf /usr/share/zoneinfo/UTC /etc/localtime
passwd -l root
systemctl enable NetworkManager bluetooth sddm pacman-init qemu-guest-agent avahi-daemon cups.socket firewalld
# Entrada cerrada salvo lo que permite /usr/lib/firewalld/zones/liminal.xml.
sed -i 's/^DefaultZone=.*/DefaultZone=liminal/' /etc/firewalld/firewalld.conf
# Los nombres «.local» de impresoras y otros equipos. Con /etc/mdns.allow, porque la variante «minimal» deja de
# funcionar en las redes cuyo DNS contesta a todo.
sed -i '/^hosts:/s/ resolve/ mdns4 [NOTFOUND=return] resolve/' /etc/nsswitch.conf
systemctl set-default graphical.target
# Lo mismo que en os/pacman.conf: que no vuelvan al lanzador al actualizar.
sed -i 's|^\[options\]$|&\nNoExtract = usr/share/applications/assistant.desktop usr/share/applications/designer.desktop usr/share/applications/linguist.desktop usr/share/applications/qdbusviewer.desktop usr/share/applications/qv4l2.desktop usr/share/applications/qvidcap.desktop usr/share/applications/lstopo.desktop usr/share/applications/cups.desktop usr/share/applications/mpv.desktop usr/share/applications/systemsettings.desktop usr/share/applications/kdesystemsettings.desktop usr/share/wallpapers/Next/*|' /etc/pacman.conf

# El de Arch viene con todos los servidores comentados.
cat > /etc/pacman.d/mirrorlist <<'EOF'
Server = https://geo.mirror.pkgbuild.com/$repo/os/$arch
Server = https://fastly.mirror.pkgbuild.com/$repo/os/$arch
EOF

getent group i2c >/dev/null || groupadd -r i2c
useradd -m -s /usr/bin/fish -G wheel,video,i2c liminal
passwd -d liminal
echo i2c-dev > /etc/modules-load.d/i2c-dev.conf
# Aquí no hay systemd en marcha: los servicios se activan a mano.
runuser -u liminal -- env HOME=/home/liminal USER=liminal XDG_RUNTIME_DIR=/tmp dbus-run-session liminal install --force
systemctl --global enable ydotool

# La sesión viva: abre el instalador en vez de la bienvenida de Umbra y no se bloquea ni se suspende a mitad.
# Va en la carpeta de «liminal», que el sistema instalado no conserva.
home=/home/liminal
mkdir -p "$home"/.config/{hypr/custom,illogical-impulse} "$home"/.local/state/quickshell/user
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
    hl.exec_cmd("qs -n -p $HOME/.config/quickshell/ii/instalador.qml")
end)
EXECS
# El dock aparece al cerrar la ventana, con el instalador el primero (su lanzador es del paquete liminal-setup).
cat > "$home/.config/illogical-impulse/config.json" <<'CONFIG'
{"dock": {"enable": true, "hoverToReveal": false, "monochromeIcons": false, "pinnedApps": ["liminal-setup", "firefox", "liminal-archivos", "kitty"]}}
CONFIG
chown -R liminal: "$home"

# Cancelar un aviso de permiso cuenta como contraseña errónea. Con los 3 intentos de fábrica, tres cancelaciones
# dejaban la cuenta bloqueada 10 minutos.
sed -i 's/^# *deny *=.*/deny = 10/' /etc/security/faillock.conf
grep -qx 'deny = 10' /etc/security/faillock.conf
