# vela

Desktop profile, theme, and Eww shell manager for `bspwm`. Written in Rust.

## Features

- Switch desktop profiles (`silence`, `core`, `pulse`) and color themes across `bspwm`, `kitty`, `rofi`, `picom`, and `eww`.
- Animated Pulse wallpapers (`mpv`) with static fallbacks.
- Eww top/bottom/left/right bar, floating Control Center, Power modal, and Profile/Theme switcher.
- Control Center pill toggle for window borders (`bspc config border_width`).
- Safe backup/restore journal for managed configuration files.

## Requirements

- Linux with X11 and `bspwm`
- `eww`, `picom`, `kitty`, `rofi`, `mpv`, `python3`
- Nerd Font (`Hack Nerd Font` or `FontAwesome`) for icons
- Rust toolchain (`cargo`)

## Build & Install

```bash
cargo build --release
cp target/release/vela ~/.local/bin/vela
```

Make sure `~/.local/bin` is in your `PATH`.

## Usage

```bash
vela profile <mode> <theme>
vela profile --restore
```

Modes: `silence`, `core`, `pulse`.

Included themes: `abyss`, `forest`, `glacier`, `lunar`, `nocturne`, `nova`, `predator`, `silence`, `trench`.

Example:

```bash
vela profile pulse forest
```

## License

MIT
