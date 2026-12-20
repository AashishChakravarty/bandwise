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

## How it compares

Bandwise measures what your apps use; it does not block them. This is where it sits beside the tools
people most often weigh it against.

| Tool | What it does | Cost | Beside Bandwise |
|---|---|---|---|
| **Bandwise** (Mac and Windows) | Records how much data each app uses, hour by hour, and shows your live speed. | Free, open source | Measures and notifies. It does not block anything. |
| **Activity Monitor** (built into macOS) | Shows what each process has sent and received since it started. | Free, built in | It keeps no history. Bandwise records each app's usage hour by hour and charts it. |
| **Data usage in Settings** (built into Windows) | Lists each app's usage over the last 30 days. | Free, built in | It gives one total per app. Bandwise adds hourly and daily history, charts, budgets and alerts. |
| **Little Snitch** (Mac) | A firewall: it alerts you when an app connects and lets you allow or block it. | Paid | Bandwise is not a firewall. It answers how much data an app used, not whether it may connect. |
| **LuLu** (Mac) | A firewall that alerts you to new outgoing connections and lets you block them. | Free, open source | The same difference: LuLu decides what may connect, Bandwise measures what was used. |
| **TripMode** (Mac) | Stops apps using data on hotspots and other metered connections. | Paid; its free mode shows live usage only | Bandwise shows what used data on a costly connection but does not stop it. |
| **iStat Menus and Stats** (Mac) | Menu bar monitors for the whole system: processor, memory, disks, network and more. | iStat Menus is paid; Stats is free and open source | Bandwise covers network usage only, with per-app history, budgets and insights. |
| **GlassWire** (Windows) | A network monitor and firewall. | Free, with a paid plan for longer history and blocking | Bandwise keeps its full history for free, and it does not block. |

Checked in December 2026. Other apps change, and their own sites have the current details.

## FAQ

**Is Bandwise free?**

Yes. Bandwise is free and open source, under the MIT licence, and there is no account to create.

**How do I install Bandwise on a Mac?**

Download the `.dmg` file from the [Releases page](https://github.com/AashishChakravarty/bandwise/releases/latest), open it and drag Bandwise onto Applications. Or paste one command into a terminal: `curl -fsSL https://aashishchakravarty.github.io/bandwise/install.sh | sh`. It needs macOS 12 or later and runs on Apple silicon and Intel Macs.

**How do I install Bandwise on Windows?**

Download the file ending in `-setup.exe` from the [Releases page](https://github.com/AashishChakravarty/bandwise/releases/latest) and run it. It installs for your user account, without administrator rights, on Windows 10 and 11.

**How do I see which apps are using my internet?**

Open the Apps screen. It lists every app's downloads and uploads for today, the last 7 or 30 days, this month or any dates you pick, and each app has its own daily and hourly history. On a Mac, the menu bar popover also shows what each app is downloading and uploading right now.

**How do I show my internet speed in the Mac menu bar?**

Install Bandwise and your live download and upload speed sits in the menu bar, in Mbps or MB/s. Settings has five styles for it: upload over download, download and upload, download only, today's usage, or just an icon.

**Does macOS have a built-in way to see data usage per app?**

Partly. Activity Monitor's Network tab shows how much each process has sent and received since it started, but it keeps no history. Bandwise records each app's usage hour by hour, so you can look back at any day, week or month.

**How do I check data usage per app on Windows?**

Windows lists each app's usage for the last 30 days in Settings, under Network & internet, Data usage. Bandwise reads the same records while it is open and adds hourly and daily history, charts, per-app budgets and alerts.

**Is Bandwise an alternative to Little Snitch, TripMode or GlassWire?**

For seeing what uses your data, yes: Bandwise is free and open source and records every app's usage hour by hour. It is not a firewall, though. Those apps can block connections or apps; Bandwise only measures and notifies.

**Does Bandwise send my data anywhere?**

No. Your usage history is a small database file on your own device, and there is no account, no analytics and no server. Bandwise goes online only to look for its own updates in this project's GitHub releases, and to run a speed test when you start one.

**Where does Bandwise keep my data?**

In a small SQLite database file in your user folder: `~/Library/Application Support/Bandwise` on a Mac and `%APPDATA%\Bandwise` on Windows. Nothing is uploaded.

**Does it work on Windows?**

Yes, on Windows 10 and 11. The Windows version is new and experimental: it lives in the notification area and has the Overview, Apps, Activity and Settings screens. Windows reports what each app used, not what it is using this second, so there are no live per-app speeds there.

**Can Bandwise show how much data my other devices use?**

No. Bandwise measures the device it runs on; how much your other devices use is known only to your router. On a Mac it can list the devices on your network, with when each was first and last seen. See [Limits](#limits) and [How it works](#how-it-works).

**Can it block an app or limit its data?**

Not for a single app. A budget sends a notification when an app passes its daily or monthly limit; it does not block the app. On a Mac you can switch on a speed limit, which caps the whole Mac's download and upload speed.

**Why does my computer warn me when I open Bandwise?**

Bandwise is not signed by Apple or Microsoft, because both need paid developer accounts, so a copy downloaded with a browser brings up a warning the first time you open it. See [Opening a build someone shared with you](#opening-a-build-someone-shared-with-you). On a Mac, a copy installed with the terminal command opens without the warning.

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
