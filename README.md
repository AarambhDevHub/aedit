# Aarambh Edit (`aedit`)

[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](#license)
[![YouTube Course](https://img.shields.io/badge/YouTube-Watch%20the%20course-red.svg)](https://youtu.be/0v3XT02FPfc)

A VS Code-style code editor that lives in your terminal. Explorer, tabs, syntax highlighting, fuzzy file search, find and replace, mouse support, and a **real embedded terminal**, all in one Rust binary built with [Ratatui](https://ratatui.rs).

Built on camera for the Aarambh Dev Hub YouTube channel — [watch the full course](https://youtu.be/0v3XT02FPfc).

> Demo GIF coming soon.

## Table of Contents

- [Features](#features)
- [Install and run](#install-and-run)
- [Keybindings](#keybindings)
- [Configuration](#configuration)
- [Architecture in one minute](#architecture-in-one-minute)
- [Versions](#versions)
- [Tests](#tests)
- [Community and Support](#community-and-support)
- [License](#license)

## Features

- File explorer that respects `.gitignore`, live-updating when files change on disk
- Tabs, dirty markers, close and reload confirmations
- Rope-based text buffer, undo/redo with sensible grouping, auto-indent, bracket matching
- Syntax highlighting for most languages (syntect + the two-face pack), lazy and cached
- Quick open (`Ctrl+P`) and command palette (`Ctrl+Shift+P` or `F1`) with fuzzy matching (nucleo)
- Find, replace, replace all, case toggle, go to line
- Embedded shell in a pty (portable-pty + vt100 + tui-term), with scrollback and resize
- Mouse: click, drag-select, wheel, drag borders to resize panels
- Dark and Light themes, true colour with automatic 256-colour fallback
- Config file with key overrides

## Install and run

```bash
cargo install --path .        # or: cargo build --release
aedit                         # welcome screen: pick a folder
aedit .                       # open a folder
aedit src/main.rs             # open a file (its folder becomes the workspace)
aedit --theme light ~/code/app
```

Requires Rust 1.88 or newer (edition 2024). Tested on Linux; macOS and Windows should work (Windows needs Windows Terminal or another ConPTY-capable terminal).

## Keybindings

| Key | Action |
| --- | --- |
| `Ctrl+P` | Go to file |
| `Ctrl+Shift+P` / `F1` | Command palette |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / Save all |
| `Ctrl+W` | Close tab |
| `Ctrl+Tab`, `Ctrl+PgDn`, `Alt+Right` | Next tab |
| `Ctrl+Shift+Tab`, `Ctrl+PgUp`, `Alt+Left` | Previous tab |
| `Ctrl+B` | Toggle explorer |
| `` Ctrl+` ``, `Ctrl+T` (also `Ctrl+Space`) | Toggle terminal |
| `Alt+1` / `Alt+2` / `Alt+3` | Focus explorer / editor / terminal |
| `Ctrl+F` | Find |
| `Ctrl+H`, `Ctrl+R` | Replace |
| `F3` / `Shift+F3` | Next / previous match |
| `Alt+C`, `Alt+A` (in find box) | Case sensitive, replace all |
| `Ctrl+G` | Go to line |
| `Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z` | Undo, redo |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` / `Ctrl+A` | Copy, cut, paste, select all |
| `Alt+[` / `Alt+]` | Narrow / widen explorer |
| `Alt+-` / `Alt+=` | Shorter / taller terminal |
| `Ctrl+Q` | Quit |
| In explorer: `N`, `Shift+N`, `F2`, `Delete`, `H`, `?` | New file, new folder, rename, delete, hidden files, help |

Terminals cannot report every chord, so several actions have fallbacks (listed above with `/` or commas).

## Configuration

`~/.config/aedit/config.toml` (override the directory with `AEDIT_HOME`):

```toml
theme = "dark"
tab_width = 4
show_hidden = false
sidebar_width = 30
terminal_height = 12

[keys]
"ctrl+d" = "toggle-theme"      # key = command id from the palette
```

Logs go to `aedit.log` in the same app directory.

## Architecture in one minute

One `App` owns all state. One channel carries every event (keys, mouse, paste, resize, ticks, pty output, file changes). `handle_event` is the only function that changes state, and the screen is redrawn only when something visible changed. See `src/app/` for the loop, `src/editor/` for the text engine, `src/terminal/` for the pty, `src/ui/` for drawing.

```
src/
├── app/        state, event dispatch, keys, mouse, actions, overlays
├── editor/     rope buffer, cursor, undo/redo, document, search, highlight, view
├── explorer/   file tree (gitignore-aware) and file operations
├── terminal/   pty session and key encoding
├── ui/         drawing for every panel and pop-up
└── ...         config, keymap, theme, cli, watcher, clipboard, input
```

## Versions

Last verified: 2026-12-04

| Tool / crate | Version |
| --- | --- |
| Rust | 1.97.0 |
| ratatui | 0.30.2 |
| ropey | 1.6.1 |
| syntect / two-face | 5.3.0 / 0.5.3 |
| portable-pty | 0.9.0 |
| tui-term | 0.3.4 |
| nucleo | 0.5.0 |
| notify | 9.0.0 |
| ignore | 0.4.35 |
| arboard | 3.7.0 |
| clap | 4.6.10 |

## Tests

```bash
cargo test                                  # 183 tests: unit + whole-app (TestBackend) + real pty
cargo clippy --all-targets -- -D warnings
```

## Community and Support

- 🎬 Full video course: [https://youtu.be/0v3XT02FPfc](https://youtu.be/0v3XT02FPfc)
- 🐙 GitHub: [https://github.com/AarambhDevHub](https://github.com/AarambhDevHub)
- 💬 Discord: [https://discord.gg/HDth6PfCnp](https://discord.gg/HDth6PfCnp)
- 💼 LinkedIn: [https://www.linkedin.com/in/darshan-vichhi-rust-developer/](https://www.linkedin.com/in/darshan-vichhi-rust-developer/)
- ☕ Support: [https://buymeacoffee.com/aarambhdevhub](https://buymeacoffee.com/aarambhdevhub)
- 💳 Donate with Razorpay: [https://razorpay.me/@aarambhdevhub](https://razorpay.me/@aarambhdevhub)

If this helped you, you can support the channel through the links above. Questions and ideas are welcome in the Aarambh Dev Hub Discord.

## License

MIT
