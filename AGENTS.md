# Bandwise

An app that tracks a device's internet usage per app. On a Mac a menu bar item shows live speed in a
configurable style, and its popover has today's and this month's totals and the top apps. The dashboard
window (Overview, Apps, Activity, Devices, Speed Test, Settings) has history, charts and insights. It is
built with Tauri 2: a Rust engine and shell, and an interface in TypeScript. It runs on macOS and Windows.

## Commands

- `cargo test`: checks for the Rust engine (`crates/bandwise-core`) and the app shell.
- `cd app && npx tauri dev`: run the app (debug builds use `usage-dev.sqlite`, a copy of the real data).
- `cd app && sh scripts/snapshot.sh <dir>`: render every screen and the menu bar popover from sample data
  to PNGs (1200 and 390 wide, light and dark, and the wide layout as Windows shows it) with headless
  Chrome on a Mac. This is the visual check for the interface. `SNAPSHOT_WIDE=1220,1500` renders the wide
  screens whole.
- `BANDWISE_MENU_BAR_DIR=<dir> cargo test -p bandwise every_style`: write the menu bar item in every
  style to PNGs (on white).
- `cd app && npx tauri build --target universal-apple-darwin`: package the Mac app (arm64 + x86_64,
  ad-hoc signed) as `target/universal-apple-darwin/release/bundle/macos/Bandwise.app` and
  `bundle/dmg/Bandwise_<version>_universal.dmg`. The version lives in `app/src-tauri/tauri.conf.json`. A
  packaged build writes to the real database: run it with `BANDWISE_DB=<absolute path>` when testing.
- `cd app && npx tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis`: build
  the Windows installer on a Mac, as
  `target/x86_64-pc-windows-msvc/release/bundle/nsis/Bandwise_<version>_x64-setup.exe` (unsigned). Needs
  the Rust target `x86_64-pc-windows-msvc`, `cargo-xwin`, and Homebrew's `llvm`, `lld` and `makensis`.
  `cargo xwin check` and `cargo xwin clippy` with `-p bandwise --target x86_64-pc-windows-msvc` check the
  Windows code. A Mac cannot run the result: Windows changes are tested by a person on a Windows PC.
- Releases: add the version to `CHANGELOG.md`, then push a tag such as `v1.1.0` that matches the version
  in `app/src-tauri/tauri.conf.json`.
  `.github/workflows/release.yml` builds the Mac app and the Windows installer, signs the update files
  and attaches them, with `latest.json`, to a draft GitHub Release; publishing the draft is what makes
  installed copies see the update. The same build by hand:
  `TAURI_SIGNING_PRIVATE_KEY="$(cat <key file>)" npx tauri build --config src-tauri/tauri.release.conf.json`.
  The private signing key lives outside the repository and in the repository's Actions secrets
  (`TAURI_SIGNING_PRIVATE_KEY`); only its public half is in `tauri.conf.json`. Never commit the key: a
  copy of it lets anyone publish updates the app will accept, and losing it strands installed copies.
- `cargo test -p bandwise -- --ignored real_speed_test` (uses about 80 MB) and `-- --ignored real_scan`
  (needs Local Network access): live checks of the speed test and the device scan.
- Data on a Mac: `~/Library/Application Support/Bandwise/usage.sqlite` (schema version in
  `PRAGMA user_version`). On Windows it is `%APPDATA%\Bandwise\usage.sqlite`.

## Layout

- `crates/bandwise-core/`: the engine, with no interface and no platform code. nettop and ARP parsing,
  time keys, formatting and axis ticks (`core.rs`); the SQLite store and its migrations (`store.rs`);
  insights (`insights.rs`); per-app budgets (`budgets.rs`); the subnet sweep list (`network.rs`);
  speed-test parsing (`speed_test.rs`); turning a system's own usage records into hourly history
  (`records.rs`).
- `app/src-tauri/src/`: the Tauri shell. `lib.rs` (state, commands, tray, launch), `popover.rs` (the menu
  bar popover's data and window), `appkit.rs` (the menu bar label image, SF Symbols and app icons, drawn
  with AppKit), `sampler.rs` (nettop and interface counters; `windows.rs` on Windows, which copies
  the per-app records Windows keeps and reads the adapters' counters), one module
  per screen (`overview.rs`, `apps.rs`, `activity.rs`, `devices.rs`, `speed_test.rs`, `settings.rs`),
  `charts.rs`, `alerts.rs`, `updates.rs` (checking for and installing new versions), `database.rs`
  (which file, and the one-instance claim), and for macOS only
  `system.rs` (route, ARP table, sweep, boot time, osascript), `costly.rs` (Network framework path
  monitor) and `notify.rs` (alerts through the UserNotifications framework: permission asked at launch,
  sound, clicks).
- `app/src/`: the interface in TypeScript, one file per screen, `popover.ts`, `charts.ts`, `pictures.ts`
  (SF Symbols and app icons), `api.ts` and `mock.ts` (sample data). `app/public/icons/` holds the
  look-alike icons Windows shows in place of SF Symbols, one file per symbol name. `styles.css` is the
  shared and small-screen look; `mac.css` is the desktop look (the wide layout and the popover).
- `docs/`: the project's public page, which GitHub Pages serves from `main` as it is, at
  `https://aashishchakravarty.github.io/bandwise/`. `index.html` is the whole page (no build step; open
  the file in a browser to see it), `install.sh` is the one-command install for a Mac, and
  `screenshots/` holds the pictures: the PNGs are the README's, and the WebP pairs (`-light`, `-dark`) are
  the page's. Those are the snapshot script's renders at double size (Chrome's
  `--force-device-scale-factor=2`), the popover on a see-through background
  (`--default-background-color=00000000`, with the frame page set to `color-scheme: light dark`), saved with
  `cwebp -lossless`. For search engines and link previews the page carries its title and description,
  structured data (the app, and the questions section as a FAQ), `sitemap.xml`, `social.jpg` (the
  1200x630 preview picture) and `llms.txt` (a plain summary for AI tools). The comparison table and the
  questions appear three times, word for word: on the page, in the README (`How it compares`, `FAQ`) and
  in `llms.txt`. Change all three together, and move the page's `Last updated` date and `dateModified`
  with them. Every file committed here is published.

## Conventions

- Test a change end to end: run the app, render the snapshots and look at them.
- Stage files by name, and never commit keys, passwords or local data.
- Comment only what the code cannot show.

## Gotchas

- nettop buffers its output to a pipe, so it runs on a pseudo-terminal.
- nettop spins at full CPU when its stdin reaches end-of-file, and it outlives a crashed parent, hence the
  `/bin/sh` watchdog.
- nettop snapshot counters can go down, so it runs in `-d` delta mode with the first block (lifetime
  totals) dropped.
- Per-app samples arrive every 2 seconds (`nettop -s 2`).
- Without Local Network permission, macOS returns an empty ARP table (no error) to the app. The permission
  covers the app's own process only: child processes such as `arp` keep seeing an empty table even when it
  is granted. So the ARP table is read in-process (`sysctl`, parsed by `parse_arp_table`).
- The app is ad-hoc signed, so a rebuild may need Local Network access granted again.
- Programs started from a terminal or by an agent usually have no Local Network access, so the device
  scan finds nothing there.
- Names come from `getnameinfo` for answering hosts only; a reverse lookup of every swept address is slow.
- The database runs in WAL mode with a 5-second busy timeout, and every write goes through the store's
  `transaction`, which commits or rolls back. Without that, a read by any other connection makes a write
  fail and leaves its transaction open, so samples are silently never saved.
- The public page (`docs/index.html`) keeps some things hidden until an animation shows them. A renderer
  that fast-forwards time (a search crawler, or headless Chrome with `--virtual-time-budget`) runs timers
  but draws almost no frames, so nothing started ever finishes. The page's script therefore puts
  everything in its finished state after 2.6 seconds when fewer than 30 frames were drawn. A still render
  of the page needs a time budget above 3 seconds.
- Update files are only made by a build that is given `tauri.release.conf.json`; an ordinary build
  needs no signing key. A debug build never looks for updates on its own.
- `docs/install.sh` (the one-command install for a Mac) downloads a release's update file by name,
  `Bandwise_<version>_universal.app.tar.gz`. Renaming the release files breaks it. Test it with
  `BANDWISE_DIR=<folder>` so it leaves the installed app alone.
- Only one copy may run per database (a lock on `usage.lock` beside it); a second exits at once. The
  debug build has its own database, so it runs beside the installed app.
- Mac-only settings live in `app/src-tauri/tauri.macos.conf.json` (the window starts hidden) and
  `Info.plist` (no Dock icon, the Local Network text); Windows-only ones in `tauri.windows.conf.json`.
  Tauri merges them into the build.
- Everything in `mac.css` for the dashboard sits inside `@media (min-width: 721px)` and
  `body:not(.phone)`, and markup only the wide layout shows has the class `mac-only`. The 390-wide
  snapshots and the small-screen layout must come out pixel-identical after a desktop change.
- On Windows the app uses the wide desktop layout with the body class `windows`. Markup that needs macOS
  has the class `needs-mac` and its Windows stand-in `windows-only`. `&windows=1` shows this in the sample
  data, and the snapshot script renders it as `*-windows-*.png`.
- The page's content security policy blocks `style` attributes and `data:` images. Set styles from
  script, and get pictures through the `picture` command as blob addresses.
- A relative address in a CSS variable is resolved against the stylesheet that uses it, not the page, so
  a picture's address put in one must be absolute.
- On recent macOS a status item's window is not in the app's own window list, so the menu bar item cannot
  be checked by listing windows; the popover and dashboard windows can.
- The UserNotifications framework only works from an app bundle, and asking for its centre from a bare
  binary raises an exception. `notify::available` guards it; unbundled runs (`tauri dev`) send alerts
  through the notification plugin instead, with no sound and no click handling.
- macOS places a new menu bar item a moment after launch. Until then the tray's rectangle has no height,
  so anything that needs the item's place at launch has to wait for it.
