<p align="center"><img src="assets/logo/drift-256.png" width="128" alt="Drift logo: hand-drawn pixel waves"></p>

# Drift

**Drift is an Arc successor**: a calm, sidebar-first browser that carries on the ideas of Arc. It is an independent project, not affiliated with or endorsed by The Browser Company.

Drift runs on its own engine. It uses no Chromium, no Gecko and no WebKit. The HTML parser, CSS cascade and layout, display list, painting, networking (rustls) and UI were written for Drift in Rust. JavaScript runs on [Boa](https://github.com/boa-dev/boa), a pure-Rust JS engine, with Drift's own DOM and Web API layer.

## Features

- **Sidebar and Spaces.** Tabs sit in a vertical sidebar. Each Space has its own colours and its own cookie profile.
- **Favorites, Pinned and Today.** Pin or favourite tabs by dragging them. Today's tabs auto-archive into the Library.
- **Command Bar.** Ctrl+T gives one bar for URLs, search, open tabs, history and commands.
- **Theme editor.** An Arc/Zen-style gradient picker with up to 3 colours, intensity, grain, and light or dark.
- **Little Drift.** A small frameless window for quick lookups that you can promote into the main window (`drift --little [URL]`).
- **Boosts.** Per-site Night mode, Reader, font, zoom, Zap (hide elements), a colour tint, and a custom CSS editor.
- **Split View, Peek, Folders, Capture, Air Traffic Control** (route sites to a Space).
- **Status pages.** Drift's own pages for HTTP errors and for no connection.
- **JavaScript.** DOM, events, timers, fetch/XHR, storage, history, URL, and more.
- **Site permissions.** Ask, Allow, Allow this time and Block for notifications, clipboard read and write, local network access, automatic downloads, JavaScript, images, pop-ups and third-party cookies.
  - Choices are saved per site.
  - The address bar shows an indicator for each site.
  - `drift://permissions` manages them.
  - Permissions-Policy headers are respected.
  - APIs Drift doesn't implement are reported as unsupported instead of being faked.

## Build and run

```sh
cargo build --release
./target/release/drift            # main window
./target/release/drift --little   # Little Drift only
```

The profile (spaces, tabs, history, boosts, `permissions.json`) lives in the platform data directory. Set `DRIFT_PROFILE=/some/dir` to use another one.

## Status

Drift is early software. Many websites render well, but its engine is young, so expect gaps in CSS and Web API coverage. Bug reports with a URL and a screenshot are very welcome.

## Credits

- [Inter](https://rsms.me/inter/) and [Instrument Serif](https://github.com/Instrument/instrument-serif) fonts, SIL Open Font License; DejaVu fonts, Bitstream Vera licence.
- Search engine logos from [SVG Logos](https://github.com/gilbarbara/logos) and [Simple Icons](https://simpleicons.org/), both CC0. The logos are trademarks of their owners and are shown only to identify each search engine.

## Logo

The Drift logo is hand-drawn pixel art by Praneeth Ashok Kumar. It lives in `assets/logo/` at several sizes, plus `drift.ico` for Windows.

## License

Drift is released under the [MIT License](LICENSE).
