# Bandwise

[![CI](https://github.com/AashishChakravarty/bandwise/actions/workflows/ci.yml/badge.svg)](https://github.com/AashishChakravarty/bandwise/actions/workflows/ci.yml)

See where your internet goes. Bandwise is a free, open-source app that shows your live download and upload
speed and records how much data each app uses, hour by hour, with charts and plain-language insights.

Everything stays on your device. There is no account, no analytics and no server.

Website: [aashishchakravarty.github.io/bandwise](https://aashishchakravarty.github.io/bandwise/)

![Overview: daily totals, live speed, the last 30 days and insights](docs/screenshots/overview.png)

It is built with [Tauri 2](https://tauri.app): a Rust engine and an interface in TypeScript, shared by
both platforms.

| Platform | State |
|---|---|
| macOS 12 or later | The most complete. Lives in the menu bar. |
| Windows 10 and 11 | New and experimental. Lives in the notification area. |

## Features

- **Live speed**, in Mbps or MB/s. On a Mac it sits in the menu bar in five styles (upload over
  download, inline, download only, today's usage, or just an icon), at a fixed width so other menu bar
  items don't jump around. On Windows it is the tooltip of the notification-area icon.
- **Per-app usage**: every app's downloads and uploads for today, 7 days, 30 days, this month or any
  dates you pick, with each app's own daily and hourly history. On a Mac, helper processes count towards
  their app, so "Google Chrome Helper" is Google Chrome.
- **Per-app data budgets**: give any app a daily or monthly limit, in MB or GB, and get a notification
  when it passes it.
- **Activity**: usage and peak speed hour by hour for any day, and a weekday × hour heatmap of when you
  use the most data.
- **Insights**: a monthly forecast against your limit, week-on-week change, the app using the most data
  today, your busiest hour and apps uploading more than they download.
- **Usage alerts**: a notification when a daily or monthly limit is passed.
- **Light or dark**, or whatever the system uses.
- **Updates itself** from this project's releases, or only when you ask, as you prefer. Every update is
  signed, and the app installs nothing that fails the check.

On a Mac only, for now:

- **A menu bar popover** with today's and this month's totals, a live speed graph and the top apps.
- **Live per-app speed**: what each app is downloading and uploading right now.
- **Costly connections**: on a Personal Hotspot, cellular or Low Data Mode network, the menu bar shows
  it, the popover lists what used data on costly connections today, and the Apps page can filter to them.
- **Speed tests** with macOS's built-in `networkQuality`, saved and charted over time.
- **Devices on your network**, with when each was first and last seen; you can rename them.
- **Speed limit**: an optional cap on the Mac's download and upload speed.

| Activity | Apps |
|---|---|
| ![Hourly usage, peak speed and weekly heatmap](docs/screenshots/activity-dark.png) | ![Per-app usage with history](docs/screenshots/apps.png) |

| Menu bar popover | Windows |
|---|---|
| ![Totals, live speed and top apps](docs/screenshots/popover.png) | ![The dashboard on Windows](docs/screenshots/windows.png) |

The pictures are drawn from sample data.

## Download

Get the latest version from the
[Releases page](https://github.com/AashishChakravarty/bandwise/releases/latest):

- **macOS:** the `.dmg` file. Open it and drag Bandwise onto Applications. It runs on Apple silicon
  and Intel Macs.
- **Windows:** the `-setup.exe` file. It installs for your user account, without administrator rights.

On a Mac you can also install it from a terminal with one command, which downloads the latest version
into Applications and opens it:

```sh
curl -fsSL https://aashishchakravarty.github.io/bandwise/install.sh | sh
```

The first time you open a copy downloaded with a browser, the system warns that the app is unsigned:
[here is how to open it](#opening-a-build-someone-shared-with-you). After that Bandwise keeps itself up
to date.

## Build

To build it yourself you need [Rust](https://rustup.rs),
[Node.js](https://nodejs.org) 20 or later and
[Tauri's prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
cd app
npm install
npx tauri dev      # run it
npx tauri build    # package it for the system you are on
```

- **macOS, for both Apple silicon and Intel:** `npx tauri build --target universal-apple-darwin`.
- **Windows, from a Mac:** see the cross-compiling command in [AGENTS.md](AGENTS.md).

### Opening a build someone shared with you

The builds are not signed by Apple or Microsoft (both need paid developer accounts), so each system warns
the first time:

- **macOS** says it can't verify the app. Click **Done**, open **System Settings › Privacy & Security**,
  scroll to "Bandwise was blocked…" and click **Open Anyway**.
- **Windows** says it "protected your PC". Click **More info**, then **Run anyway**.

## Permissions

| System | What | Why | When it is asked |
|---|---|---|---|
| macOS | Local Network | To list the devices on your network. Without it, macOS hides them from the app. | The first device scan |
| macOS | Notifications | Usage alerts | First launch |
| macOS | Administrator password | To switch the speed limit on or off | Each time you switch it |

Windows asks for nothing: Bandwise runs without administrator rights.

## How it works

- **Live speed** comes from the system's byte counters for your network adapters, read every 2 seconds.
- **Per-app usage** on a Mac comes from macOS's `nettop`, grouped by the app each process belongs to. On
  Windows it is copied from the records the system itself keeps (the ones behind its Data usage
  settings) while Bandwise is open.
- **History** is a small SQLite file in your user folder: `~/Library/Application Support/Bandwise` on a
  Mac, `%APPDATA%\Bandwise` on Windows.
- **Devices** are found by sending one empty UDP packet to each address on your home network, then
  reading the ARP table. This only runs on private networks of up to 1,024 addresses and can be turned off.
- **Speed tests** run Apple's `networkQuality`. Each test uses about 80 MB of data.
- **The speed limit** uses macOS's built-in `pfctl` and `dnctl` in a firewall anchor of its own, so your
  other firewall rules are untouched.

## Limits

- Bandwise measures **the device it runs on**. How much your other devices use is known only to your
  router, and most home routers don't offer it to other apps.
- On a Mac, history has gaps while the app isn't running. Turn on **Open at login** in Settings.
- Windows reports what each app used, not what it is using this second, so there are no live per-app
  speeds there.
- Budgets notify; they don't block apps.
- Months are calendar months, so they may not match your provider's billing cycle.

## Development

```sh
cargo test                               # the engine's and the app's checks
cd app && sh scripts/snapshot.sh shots   # render every screen from sample data (needs a Mac and Chrome)
```

The engine is in `crates/bandwise-core`, the app shell in `app/src-tauri` and the interface in `app/src`.
[AGENTS.md](AGENTS.md) lists the commands, the layout and the gotchas found along the way.

Contributions are welcome. Please run `cargo test` before opening a pull request.

[CHANGELOG.md](CHANGELOG.md) lists what changed in each version.

## License

[MIT](LICENSE). The Windows icons are Microsoft's
[Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons), also MIT.
