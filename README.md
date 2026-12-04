# Bandwise

See where your Mac's internet goes. Bandwise is a free, open-source macOS app that lives in the menu
bar. It shows your live download and upload speed and records how much data each app uses, hour by hour,
with charts and plain-language insights in a dashboard window.

Everything stays on your Mac. There is no account, no analytics and no server.

![Overview: daily totals, live speed, the last 30 days and insights](docs/screenshots/overview.png)

## Features

- **Live speed in the menu bar**, in five styles (upload over download, inline, download only, today's
  usage, or just an icon), in Mbps or MB/s. The label has a fixed width, so other menu bar items don't jump around.
- **Per-app usage**: every app's downloads and uploads for today, 7 days, 30 days or this month, with
  each app's own daily and hourly history. Helper processes count towards their app, so "Google
  Chrome Helper" is Google Chrome.
- **Live per-app speed**: what each app is downloading and uploading right now, and an "Active now" list
  in the menu and on the Overview.
- **Per-app data budgets**: give any app a daily or monthly limit and get a notification when it passes it.
- **Costly connections**: on a Personal Hotspot, cellular or Low Data Mode network, the menu bar shows it, the
  menu lists what used data on costly connections today, and the Apps page can filter to them.
- **Activity**: usage and peak speed hour by hour for any day, and a weekday × hour heatmap of when you
  use the most data.
- **Insights**: a monthly forecast against your limit, week-on-week change, the app using the most data
  today, your busiest hour, apps uploading more than they download, and new devices on your network.
- **Usage alerts**: a notification when a daily or monthly limit is passed.
- **Speed tests** with macOS's built-in `networkQuality`, saved and charted over time.
- **Devices on your network**, with when each was first and last seen; you can rename them.
- **Speed limit**: an optional cap on this Mac's download and upload speed.

| Activity | Apps |
|---|---|
| ![Hourly usage, peak speed and weekly heatmap](docs/screenshots/activity-dark.png) | ![Per-app usage with history](docs/screenshots/apps.png) |

| On a costly connection | Menu bar |
|---|---|
| ![Costly connection banner, live speed and active apps](docs/screenshots/popover-costly.png) | ![Menu bar speed label](docs/screenshots/menubar.png) |

## Install

Requirements: macOS 15 or later (developed on Apple silicon), and Xcode or the Command Line Tools
(`xcode-select --install`).

```sh
git clone https://github.com/<you>/bandwise.git
cd bandwise
./build.sh install      # builds Bandwise.app and copies it to /Applications
```

`./build.sh` on its own builds `Bandwise.app` in the project folder (universal: Apple silicon and Intel).
`./build.sh package` also makes `dist/Bandwise-<version>.dmg` (drag-to-Applications disk image) and a `.zip`
for sharing.

### Opening a shared build

Bandwise is signed ad hoc rather than notarized by Apple (that needs a paid developer account), so the
first time it is opened on another Mac, macOS blocks it:

1. Open the `.dmg` and drag **Bandwise** onto **Applications** (or unzip the `.zip` and move it there), then
   open it. macOS says it can't verify the app; click **Done**.
2. Open **System Settings › Privacy & Security**, scroll down to "Bandwise was blocked…" and click **Open Anyway**,
   then confirm with your password.

From then on it opens normally. Or, in Terminal: `xattr -dr com.apple.quarantine /Applications/Bandwise.app`.

## Permissions

| What | Why | When it is asked |
|---|---|---|
| Local Network | To list the devices on your network. Without it, macOS hides the ARP table from the app. | The first device scan |
| Notifications | Usage alerts | First launch |
| Administrator password | To switch the speed limit on or off | Each time you switch it |

## How it works

- **Live speed** comes from the kernel's byte counters for your network interfaces, read every 2 seconds.
- **Per-app usage** comes from macOS's `nettop` in delta mode, grouped by the app each process belongs to.
- **History** is a small SQLite file at `~/Library/Application Support/Bandwise/usage.sqlite`.
- **Devices** are found by sending one empty UDP packet to each address on your home network, then
  reading the ARP table. This only runs on private networks of up to 1,024 addresses and can be turned off.
- **Speed tests** run Apple's `networkQuality`. Each test uses about 80 MB of data.
- **The speed limit** uses macOS's built-in `pfctl` and `dnctl` in a firewall anchor of its own, so your other
  firewall rules are untouched.

## Limits

- Bandwise measures **this Mac**. How much your phone or TV uses is known only to your router, and most
  home routers don't offer it to other apps.
- History has gaps while the app isn't running. Turn on **Open at login** in Settings.
- Budgets notify; they don't block apps. Blocking an app's connections (and per-app speed limits) needs a
  macOS network extension, which requires a paid Apple Developer account to sign. It is on the roadmap.
- Months are calendar months, so they may not match your provider's billing cycle.

## Development

```sh
swift run SelfTest                                   # offline checks
swift run SelfTest live                              # adds a 5 MB download check
swift build --product Bandwise && .build/debug/Bandwise --snapshot /tmp/shots
                                                     # renders every screen from demo data to PNGs
```

The code is in `Sources/BandwiseCore` (parsing, storage, insights; covered by the self-checks) and
`Sources/Bandwise` (the SwiftUI app). `CLAUDE.md` lists the project's conventions and the gotchas found
along the way, and `docs/DECISIONS.md` explains why things are built the way they are.

Contributions are welcome. Please run `swift run SelfTest` before opening a pull request.

## License

[MIT](LICENSE)
