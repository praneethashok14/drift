<p align="center"><img src="assets/logo/drift-256.png" width="128" alt="Drift logo: hand-drawn pixel waves"></p>

# Drift

**Drift is an Arc successor**: a calm, sidebar-first browser that carries on the ideas of Arc. It is an independent project, not affiliated with or endorsed by The Browser Company.

Web pages are drawn by **[Servo](https://servo.org)**, an independent web engine written in Rust (not Chromium, not a system web view), the same on Linux, macOS and Windows. Drift renders each page offscreen with Servo and draws it into its own window, so Drift's sidebar, menus and find bar sit naturally on top. Everything around the page — the sidebar, Spaces, Command Bar, Little Drift, Boosts and the rest — is Drift's own, written in Rust. Drift's built-in pages (drift://, error pages, Drift Fishing) use a small HTML/CSS engine written for Drift.

## Features

- **Sidebar and Spaces.** Tabs sit in a vertical sidebar. Each Space has its own colours and its own cookie profile.
- **Favorites, Pinned and Today.** Pin or favourite tabs by dragging them. Today's tabs auto-archive into the Library.
- **Command Bar.** Ctrl+T gives one bar for URLs, search, open tabs, history and commands.
- **Theme editor.** An Arc/Zen-style gradient picker with up to 3 colours, intensity, grain, and light or dark.
- **Little Drift.** A small frameless window for quick lookups that you can promote into the main window (`drift --little [URL]`).
- **Boosts.** Per-site Night mode, Reader, font, zoom, Zap (hide elements), a colour tint, and a custom CSS editor.
- **Split View, Peek, Folders, Capture, Air Traffic Control** (route sites to a Space).
- **Status pages.** Drift's own pages for HTTP errors and for no connection.
- **Site permissions** (Drift's own permission prompts are not yet connected to pages drawn by Servo; those use Servo's defaults for now). Ask, Allow, Allow this time and Block for notifications, clipboard read and write, local network access, automatic downloads, JavaScript, images, pop-ups and third-party cookies.
  - Choices are saved per site.
  - The address bar shows an indicator for each site.
  - `drift://permissions` manages them.
  - Permissions-Policy headers are respected.
  - APIs Drift doesn't implement are reported as unsupported instead of being faked.

## Install

Download from the [Releases page](https://github.com/praneethashok14/drift/releases):

- **Windows:** run `DriftSetup-<version>.exe`. It installs for you without admin rights (or for everyone, if you choose), adds Drift to the Start menu and lets you pick it as your default browser.
- **macOS** (Apple silicon only): open `Drift-<version>-macos-aarch64.dmg` and drag Drift into Applications. Or unpack the `macos` tar.gz and run `./install.sh`.
- **Linux:** unpack the `linux` tar.gz and run `./install.sh` (with `sudo` to install for everyone). It adds Drift to your app menu. Arch: `paru -S drift-browser-git`.

`./install.sh --uninstall` removes it again; your profile stays. Drift isn't signed yet, so Windows may show a SmartScreen warning (More info → Run anyway), and macOS may ask you to right-click Drift → Open the first time.

To make the installers yourself after `cargo build --release`: `bash packaging/package.sh` on Linux and macOS, or `iscc packaging\windows\drift.iss` (Inno Setup 6) on Windows. They land in `dist/`.

## Build and run

The first build compiles Servo and SpiderMonkey, which takes a while (about 10 minutes on 4 cores) and needs clang, cmake and Python. On Linux also install the usual libraries (Debian/Ubuntu: `sudo apt install clang cmake libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libwayland-dev libegl-dev`; Arch: `sudo pacman -S clang cmake alsa-lib fontconfig freetype2 libxkbcommon wayland mesa`).

```sh
cargo build --release
./target/release/drift            # main window
./target/release/drift --little   # Little Drift only
```

The profile (spaces, tabs, history, boosts, `permissions.json`) lives in the platform data directory. Set `DRIFT_PROFILE=/some/dir` to use another one.

## Status

Drift is early software, and so is Servo: most sites work, but some will look or behave differently than in Chrome or Firefox. Web pages share one cookie store for now (Drift's per-Space profiles apply to its own engine). Set `DRIFT_ENGINE=drift` to view sites with Drift's own experimental engine instead. Bug reports with a URL and a screenshot are very welcome.

## Credits

- [Servo](https://servo.org), MPL-2.0, draws web pages.
- [Inter](https://rsms.me/inter/) and [Instrument Serif](https://github.com/Instrument/instrument-serif) fonts, SIL Open Font License; DejaVu fonts, Bitstream Vera licence.
- Search engine logos from [SVG Logos](https://github.com/gilbarbara/logos) and [Simple Icons](https://simpleicons.org/), both CC0. The logos are trademarks of their owners and are shown only to identify each search engine.

## Logo

The Drift logo is hand-drawn pixel art by Praneeth Ashok Kumar. It lives in `assets/logo/` at several sizes, plus `drift.ico` for Windows.

## License

Drift is released under the [MIT License](LICENSE).
