# HP Scan

A fast, lightweight native macOS desktop scanner app written in Rust for HP (and any other) **AirScan / eSCL** network scanners.

No vendor bloatware, no account login required, no drivers to install — just click **Scan Document** (or press `⌘↩`) and your scan is saved automatically with a date-based filename (`YYYY-MM-DD_HH-MM-SS.jpg` / `.pdf`).

## Features

- **Automatic Bonjour discovery** (`_uscan._tcp`) — finds your Wi-Fi scanner automatically, with optional manual IP/hostname override
- **Direct eSCL protocol** — talks straight to your scanner over HTTP without SANE or vendor drivers
- **One-click scanning (`⌘↩`)** — auto-saves to `~/Documents/Scans/YYYY-MM-DD_HH-MM-SS.jpg` (or `.pdf`)
- **Live preview** — view scanned images immediately, open in Preview, or reveal in Finder
- **Quick controls** — JPG/PDF format, Color/Grayscale, 200/300/600 DPI, A4/Letter/Full Glass, and native macOS folder picker
- **Session history** — click any recent scan to preview or locate it in Finder

## Tested Hardware

- **HP LaserJet MFP M28w** (eSCL 2.63) on macOS (Apple Silicon)
- Works with most modern network multifunction printers that support **Apple AirScan / eSCL** (HP, Canon, Epson, Brother, etc.).

## Build & Install (macOS)

Requires [Rust](https://rustup.rs/) (`cargo`).

```bash
git clone https://github.com/skyjuice/hp-scan.git
cd hp-scan

# Run directly
cargo run --release

# Or build and install ~/Applications/HP Scan.app
chmod +x bundle.sh
./bundle.sh
```

> **Note:** On first launch, macOS may prompt to allow **HP Scan** to find devices on your local network. Click **Allow**, then click **Refresh** in the app.

## License

[MIT](LICENSE)
