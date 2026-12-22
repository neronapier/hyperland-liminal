# hyperland-liminal

A [Hyprland](https://hyprland.org) desktop configuration for Arch Linux and derivatives, with a [Quickshell](https://quickshell.org) bar, sidebars, launcher, settings app and lock screen.

This is a modified version of [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) (illogical-impulse), based on commit `21733c3`. Most of the work belongs to the original project. It is not an official end-4 project.

Website: <https://liminal.mi-aula.com> · [Español](README.md) (the full documentation is in Spanish)

![Desktop](docs/img/escritorio.jpg)

## Install

Arch and derivatives only, x86_64. Run it as your normal user, without `sudo`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

It clones the repository into `~/.local/share/hyperland-liminal` and runs `./setup install`. The command works in bash, zsh and fish. To pass options, append them after `--`, for example `-- --core --skip-sysupdate`. `-- --help` lists them.

The installer writes to `~/.config` and replaces whole directories, including `~/.config/quickshell`. Accept the backup it offers. When it finishes, log out and choose the **Hyprland** session, **not the UWSM one**.

`Super` opens search, `Super+/` lists the keybinds, `Super+Enter` opens a terminal.

## Changes from the original

- Fixed: the installer now copies the scripts used by hyprlock, the fallback lock screen; the "notifications on a specific monitor" option now uses the same key in the configuration and the interface; two missing dependencies are declared (`gnome-desktop-4`, `plasma-systemmonitor`).
- Added: NVIDIA VRAM in the horizontal bar, with more GPU details in its popup; an optional "Clean GPU" button; Hyprland settings for games on hidden workspaces and full-screen video.
- Arch installer: Quickshell and two theme packages come precompiled from the official repositories, and dependencies are installed in a single `yay` transaction.

"Clean GPU" (`bar.utilButtons.showGpuClean`) is off by default. It sends SIGTERM, without asking, to your own processes that `nvidia-smi` lists as compute apps and that it recognises as llama.cpp, Ollama, vLLM, SGLang, KoboldCpp, ComfyUI or Whisper. Other Python programs are left alone, unless the script or module name starts with one of the names it looks for.

## Limits

- The quick installer is Arch-only. The Fedora, Gentoo and Nix directories are inherited and untested here.
- It does not install GPU drivers.
- Some AUR packages are still needed, and MicroTeX is compiled locally.
- Some features use internet services. Image search uploads the selected region to uguu.se before opening Google Lens.

## Update and uninstall

To update, run the install command again. It keeps `~/.config/hypr/custom` and `~/.config/illogical-impulse/config.json`, and overwrites the rest.

To uninstall, run `./setup uninstall` from `~/.local/share/hyperland-liminal`. It does not revert everything, and it deletes every file on its install list, including files that replaced yours. Review the list before confirming.

## Credits and licence

Derived from [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) and distributed under the [GPL-3.0](LICENSE), like the original. It includes [rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs) (Apache-2.0) and other third-party code listed in [licenses/README.md](licenses/README.md).

**This is a modified version. Changes were made on 22 December 2026** and are described in the [CHANGELOG](CHANGELOG.md) (Spanish). No warranty.
