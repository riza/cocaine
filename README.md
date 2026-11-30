<p align="center">
  <img src="assets/logo.png" width="200" alt="cocaine logo">
</p>

<h1 align="center">cocaine</h1>

<p align="center">
  Keep your machine awake. Like <code>caffeinate</code>, but with more kick.<br>
  A tiny Rust CLI that prevents your computer from sleeping. Works on macOS, Linux and Windows,<br>
  and lives in the menu bar on macOS.
</p>

<p align="center">
  <a href="https://github.com/riza/cocaine/actions/workflows/release.yml"><img src="https://github.com/riza/cocaine/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="https://rust-reportcard.xuri.me/report/github.com/riza/cocaine"><img src="https://rust-reportcard.xuri.me/badge/github.com/riza/cocaine" alt="Rust Report Card"></a>
</p>

## Install

### Homebrew (macOS/Linux)

```bash
brew install riza/tap/cocaine
```

### From source

```bash
cargo install --git https://github.com/riza/cocaine.git
```

Building needs a recent Rust toolchain: 1.92 is too old, 1.100 works.

### From release

Download the latest binary for your platform from [Releases](https://github.com/riza/cocaine/releases), extract, and put it in your `$PATH`.


| Platform              | Binary                                     |
| --------------------- | ------------------------------------------ |
| macOS (Apple Silicon) | `cocaine-aarch64-apple-darwin.tar.gz`      |
| macOS (Intel)         | `cocaine-x86_64-apple-darwin.tar.gz`       |
| Linux (x86_64)        | `cocaine-x86_64-unknown-linux-gnu.tar.gz`  |
| Linux (ARM64)         | `cocaine-aarch64-unknown-linux-gnu.tar.gz` |
| Windows (x86_64)      | `cocaine-x86_64-pc-windows-msvc.zip`       |


## Usage

```
cocaine [OPTIONS] [COMMAND]...
cocaine [OPTIONS] <menubar|daemon>
```

By default (no flags), cocaine prevents idle system sleep indefinitely until you hit Ctrl+C.

### Commands

| Command   | Platform | Description                                             |
| --------- | -------- | ------------------------------------------------------- |
| `menubar` | macOS    | Put cocaine in the menu bar, detached from the shell    |
| `daemon`  | all      | Run cocaine in the background (`start`/`stop`/`status`) |

### Options


| Flag | Long               | Description                                    |
| ---- | ------------------ | ---------------------------------------------- |
| `-d` | `--display`        | Prevent the display from sleeping              |
| `-i` | `--idle`           | Prevent the system from idle sleeping          |
| `-s` | `--system`         | Prevent the system from sleeping entirely      |
| `-t` | `--timeout <SECS>` | Stop after N seconds (default: 0 = indefinite) |


### Daemon mode

cocaine can run as a background daemon, keeping your machine awake without occupying a terminal.

```bash
# Start the daemon (default: prevent idle sleep)
cocaine daemon start

# Start with display-on and a 2-hour timeout
cocaine daemon start -d -t 7200

# Check if the daemon is running
cocaine daemon status

# Stop the daemon
cocaine daemon stop
```

The daemon writes a PID file to `~/.local/share/cocaine/cocaine.pid` (Linux/macOS) or `%APPDATA%\cocaine\cocaine.pid` (Windows).

### Menu bar (macOS)

`cocaine menubar` puts a bolt icon in the menu bar and returns to your shell right away; closing the terminal does not quit it. There is no Dock icon.

```bash
# Add cocaine to the menu bar (starts with sleep allowed)
cocaine menubar

# Start already awake for 1 hour, with "Keep Display Awake" checked
cocaine menubar -d -t 3600

# Prevent system sleep instead of idle sleep while awake
cocaine menubar -s
```

| Menu item              | What it does                                                         |
| ---------------------- | -------------------------------------------------------------------- |
| *status line*          | `Sleep allowed`, `Awake for 12m 03s` or `Awake · 1h 02m 05s left`    |
| **Keep Awake**         | Keep awake until turned off                                          |
| **Keep Awake For ▸**   | Keep awake for 15 minutes, 30 minutes, 1 hour, 2 hours or 5 hours    |
| **Turn Off**           | Let the machine sleep again                                          |
| **Keep Display Awake** | Also keep the display on; can be toggled while awake                 |
| **Quit cocaine**       | Remove the icon and release everything                               |

The icon is a filled bolt while awake and a crossed-out bolt otherwise. During a timed session the time left (`1:02:05`, `4:59`) sits next to the icon; when it runs out, cocaine turns itself off and stays in the menu bar. Hover the icon to see what is being prevented.

Picking a new duration while awake only changes when it ends. Each `cocaine menubar` adds its own icon, so run it once.

### Examples

```bash
# Prevent idle sleep until Ctrl+C
cocaine

# Keep the display on
cocaine -d

# Keep the display on for 1 hour
cocaine -d -t 3600

# Prevent all sleep types
cocaine -d -i -s

# Keep awake while a command runs
cocaine -d -- make build

# Keep awake during a long download
cocaine -s -- curl -O https://example.com/big-file.tar.gz
```

### In Tern

Run in a [Tern](https://stencil.so/tern) pane, `cocaine` (without a command to wrap) shows a live card instead of its status lines: what it prevents, how long it has kept the machine awake, the time left and a progress bar with `-t`, and how it ended once it stops. Tern ticks the timers itself. Set `TERN_TSP=0` to keep the plain lines.

## How it works

cocaine uses native OS APIs on each platform to prevent sleep:


| Platform    | API                                 | Mechanism                                                     |
| ----------- | ----------------------------------- | ------------------------------------------------------------- |
| **macOS**   | IOKit `IOPMAssertionCreateWithName` | Creates power assertions that are released on exit            |
| **Linux**   | systemd-logind D-Bus `Inhibit`      | Holds an inhibit file descriptor via `org.freedesktop.login1` |
| **Windows** | `SetThreadExecutionState`           | Sets `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` flags       |


Assertions / inhibitors are automatically released when cocaine exits -- whether that's through Ctrl+C, a timeout, or a child command finishing. In the menu bar, they are held only while it shows awake, and released on **Turn Off**, when the time runs out, or on **Quit**.

### Verifying

```bash
# macOS
pmset -g assertions

# Linux
systemd-inhibit --list

# Windows (PowerShell)
powercfg /requests
```

## License

[MIT](LICENSE)