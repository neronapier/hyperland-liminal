# Liminal OS

A free operating system for PCs, based on Arch Linux. It has its own installer, a desktop called **Umbra** and system snapshots you can go back to when a change goes wrong. It is made in Spanish first. The interface is also in English and, machine-translated and not yet reviewed, in twelve more languages.

- **Try it without installing.** The USB opens the full desktop. Nothing you do there is kept.
- **Snapshots.** One is saved before each software change, with Btrfs. You can go back from the Programs window or from the boot menu.
- **Disk encryption, if you want it,** with a recovery key in case you forget the password.
- **Hibernation,** turned on in Settings, under Power.
- **An interface that comes back.** If the bar and panels crash, they reopen by themselves and your windows stay open.

Website: <https://liminal.mi-aula.com> · [Español](README.md) (the full documentation is in Spanish)

![Desktop](docs/img/escritorio.jpg)

**There is no published ISO image yet.** When there is one, it will be on the [website](https://liminal.mi-aula.com/#descarga) with its SHA-256.

It needs an x86_64 computer with UEFI, 4 GiB of memory, 20 GiB of disk (40 is better) and Secure Boot turned off or in “Setup Mode”: with the latter, the installer [turns it on with keys of your computer](docs/liminal-os.md#arranque-seguro). Testing has been done in virtual machines. **Still untested on physical computers:** NVIDIA cards, games, suspend, hibernation, Wi-Fi, Bluetooth, printers and scanners. Sharing the computer with Windows is not supported.

## Umbra on Arch

If you already run Arch Linux or a derivative on x86_64, you can install the desktop alone. Umbra is a modified version of [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) (illogical-impulse), based on commit `21733c3`. Most of the work belongs to the original project, and this is not an official end-4 project. It used to be called hyperland-liminal, a name the repository and some folders keep.

Run it as your normal user, without `sudo`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

The command works in bash, zsh and fish. It downloads what Umbra needs from the [latest release](https://github.com/neronapier/hyperland-liminal/releases/latest), checks their SHA-256, updates the system with `pacman -Syu`, installs them and runs `liminal install`, which copies the configuration. It does not use the AUR or `yay`. To pass options to `liminal install`, append them after `--`, for example `-- --core`. Once installed, `liminal install --help` lists them (in Spanish).

The installation replaces whole directories in `~/.config`, including `~/.config/quickshell`. It shows a summary and asks first, and backs up what it replaces to `~/ii-original-dots-backup`. When it finishes, log out and choose the **Hyprland** session, **not the UWSM one**.

`Super` opens search, `Super+F1` lists the keybinds, `Super+Enter` opens a terminal.

### Changes from the original

- The original's Python and Bash scripts have been rewritten in Rust as a single program, `liminal`, so there is no Python environment to set up. The interface is still QML and the Hyprland configuration is still Lua. Nothing of this project remains in Python, and the QML only goes through a shell for the commands that you write or approve yourself.
- Packages that Arch does not ship are downloaded ready-made from this repository's releases. Nothing is compiled on your machine.
- Fixed: hyprlock, the fallback lock screen, now gets every file it needs; the "notifications on a specific monitor" option now uses the same key in the configuration and the interface; a missing dependency, `plasma-systemmonitor`, is declared.
- Added: NVIDIA VRAM in the horizontal bar, with more GPU details in its popup; an optional "Clean GPU" button; Hyprland settings for games on hidden workspaces and full-screen video.

"Clean GPU" (`bar.utilButtons.showGpuClean`) is off by default. It sends SIGTERM, without asking, to your own processes that `nvidia-smi` lists as compute apps and that it recognises as llama.cpp, Ollama, vLLM, SGLang, KoboldCpp, ComfyUI or Whisper. Other Python programs, such as a training run, are left alone.

### Limits of Umbra

- Arch Linux and derivatives only, x86_64.
- The full installation has been tested in a virtual machine running a fresh Arch system.
- It does not install GPU drivers.
- Some features use internet services. Image search uploads the selected region to uguu.se before opening Google Lens.

### Update and uninstall

To update, run the install command again. It keeps `~/.config/hypr/custom` and `~/.config/illogical-impulse/config.json`, and replaces the rest, backing up any file you had modified.

To uninstall, run `liminal uninstall`. It deletes only the installed files you have not modified, and offers to revert the system changes. Packages are removed separately with `pacman`.

## Credits and licence

Umbra is derived from [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) and distributed under the [GPL-3.0](LICENSE), like the original. It includes [rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs) (Apache-2.0) and other third-party code, Rust libraries and packages listed in [licenses/README.md](licenses/README.md).

**This is a modified version. Changes have been made since 22 December 2026** and are described in the [CHANGELOG](CHANGELOG.md) (Spanish). No warranty. Liminal OS is not part of or endorsed by the Arch Linux project.
