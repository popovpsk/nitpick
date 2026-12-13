<div align="center">

<img src="crates/ui_resources/assets/app-icon/128x128.png" width="96" alt="Nitpick icon" />

# Nitpick

**A fast, native app for reviewing huge merge requests, built in Rust and GPUI**

macOS · Windows · Linux

[Download](#download) · [Build from source](#building-from-source)

</div>

<img alt="Reviewing a pull request with grouped changes and side-by-side diff" src=".docs/screenshots/review.webp">

<p align="center">
  <img width="32%" alt="Unified diff with inline Markdown comment composer and comments panel" src=".docs/screenshots/comments.webp">
  <img width="32%" alt="Multi-file diff stream with viewed toggles and enclosing scope folds" src=".docs/screenshots/multi-file.webp">
  <img width="32%" alt="Side-by-side rendered Markdown diff with file tree" src=".docs/screenshots/markdown-diff.webp">
</p>

## Highlights

- **Only what the branch brings** — diffs against the merge base, so target branch commits never get in the way.
- **Progress that sticks** — step away without re-reading the same code twice, and come back after a new push to review only what actually changed.
- **Skip the noise** — keep lock files, generated code, and mocks out of your diff and progress.
- **Guided, not automated** — instead of walls of text or AI bug comments, an optional assistant works right in the UI. It breaks large diffs into self-contained groups in reading order so you review one idea at a time, and flags high-impact changes (like API, data, infra, or your own) so nothing important slips past when you aren't reading every line.
- **GitHub and GitLab without the browser** — open PRs and MRs, comment inline, resolve threads, and approve right in the diff.
- **Before you commit** — review your own staged, unstaged, and untracked changes the same way.

## Everything you'd expect

- Side-by-side, unified, or continuous all-files view, with moved-code hints and rendered Markdown diffs.
- Syntax highlighting for 25+ languages, image previews, blame, and multi-file search.
- Bring your own assistant (Claude Code, Codex, OpenCode, Pi, ACP, or an API key) — strictly read-only.
- Themes with Zed import, rebindable shortcuts, English and Russian, automatic updates.
- Read-only: never touches your files, only fetches and fast-forward pulls on request.

## Download

### macOS

**Apple Silicon (M1 and newer)** — [`arm64-dmg`](https://popovpsk.github.io/nitpick/dl/macos-arm64)

Open the dmg and move `Nitpick.app` to Applications. The app is not notarized by Apple, so macOS blocks the first launch — clear it either way:

- Launch Nitpick, then open **System Settings → Privacy & Security**, find the message about Nitpick near the bottom and click **Open Anyway**.
- Or drop the quarantine flag from a terminal and launch normally:

  ```sh
  xattr -dr com.apple.quarantine /Applications/Nitpick.app
  ```

After that it opens like any other app, and updates install themselves.

### Windows

|  | x64 *(almost every PC)* | ARM64 *(Snapdragon laptops)* |
|---|---|---|
| **Installer** *(recommended, self-updating)* | [`x64-installer`](https://popovpsk.github.io/nitpick/dl/windows-x64) | [`arm64-installer`](https://popovpsk.github.io/nitpick/dl/windows-arm64) |
| **Portable** — runs unpacked from anywhere | [`x64-portable`](https://popovpsk.github.io/nitpick/dl/windows-x64-portable) | [`arm64-portable`](https://popovpsk.github.io/nitpick/dl/windows-arm64-portable) |

The builds are not signed: in the SmartScreen dialog click *More info* → *Run anyway*. The portable zip never updates itself, so grab a new one when a release lands.

### Linux

|  | x86_64 | ARM64 |
|---|---|---|
| **AppImage** *(recommended, self-updating)* — one file, runs on any distro | [`x86_64-appimage`](https://popovpsk.github.io/nitpick/dl/linux-x86_64-appimage) | [`arm64-appimage`](https://popovpsk.github.io/nitpick/dl/linux-arm64-appimage) |
| **Debian package** — Debian, Ubuntu, Mint | [`x86_64-deb`](https://popovpsk.github.io/nitpick/dl/linux-x86_64-deb) | [`arm64-deb`](https://popovpsk.github.io/nitpick/dl/linux-arm64-deb) |

`chmod +x` the AppImage and launch it — it checks for new releases and updates itself. The `.deb` is a plain one-off package, not a repository, so grab a new one when a release lands.

All files of every release: [Releases](https://github.com/popovpsk/nitpick/releases).

## Building from source

```sh
cargo run --release
```

macOS needs the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`). Debian/Ubuntu:

```sh
sudo apt-get install libfontconfig-dev libwayland-dev libxkbcommon-x11-dev build-essential cmake clang
```

Tests and lints: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`. Releases are built by `.github/workflows/release.yml`.

## License

MIT
