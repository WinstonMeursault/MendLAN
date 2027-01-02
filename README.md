# MendLAN

[简体中文](docs/README.zh-CN.md) | [CLI and session API](docs/API.md) | [中文 API](docs/API.zh-CN.md) | [Downloads](https://github.com/WinstonMeursault/MendLAN/releases)

MendLAN is a portable tool for diagnosing a computer with its owner present. Connect both computers to a trusted LAN or phone hotspot. The owner opens a local web page or terminal. The technician uses the CLI to check hardware, read event indexes and collect diagnostic summaries. Either computer can end the session. No permanent service or cloud account is required.

Run `mendlan inspect crash` for common Windows stop names and crash file timestamps. Use `mendlan incident` to compare them with nearby events. Dump contents stay on the device.

Use `mendlan inspect network` for IPv4 and IPv6 address counts, default gateway and DNS configuration. The check sends no probes and returns no address values.

## Choose a build

Download the ZIP for **each computer** from [Releases](https://github.com/WinstonMeursault/MendLAN/releases). Both ends can use different operating systems and architectures.

| Platform | Package suffix | Notes |
| --- | --- | --- |
| Windows | `windows-x86_64`, `windows-arm64`, `windows-x86` | Prefer the native build. The 32-bit build was tested under WOW64. Diagnostics use Windows PowerShell and CIM. |
| macOS | `macos-arm64`, `macos-x86_64` | Separate Apple silicon and Intel builds. Both target macOS 11 or later. |
| Linux | `linux-x86_64`, `linux-arm64` | Static musl binaries. Ubuntu is the primary test platform. Some checks require `journalctl` or `lspci`. |

Compare the archive's SHA-256 with the release's `SHA256SUMS` before extracting. Use `Get-FileHash .\PACKAGE.zip -Algorithm SHA256` in PowerShell, `shasum -a 256 PACKAGE.zip` on macOS or `sha256sum PACKAGE.zip` on Linux. Releases lack developer certificate signing and Apple notarization. Respect OS security prompts. Start as a standard user.

## Check a computer offline

Open the owner console and select English at the top right. Choose **Check this computer offline**. Review the nine results and expand **View exact export contents** before downloading the redacted bundle. No pairing or internet is needed.

For a terminal preview run `./mendlan checkup`. To save the same data you preview, run `./mendlan checkup --export offline.jsonl` on the computer being checked. After the owner reviews and shares the file, use `./mendlan report offline.jsonl > repair.md` on the technician’s computer, or compare two redacted bundles with `./mendlan diff before.jsonl after.jsonl > diff.md` (add `--format summary` for JSON). Models and timestamps may still identify a device.

## First session

1. **Owner** — Double-click `mendlan.exe` on Windows or run `./mendlan gui` on macOS or Linux. Keep the terminal open. Choose the interface on the shared network and select **开始等待连接**. Share only the displayed IP and port. The browser URL printed in the terminal contains a private control token.
2. **Technician** — Run `./mendlan join 192.168.1.25:49761` with the owner's actual address. Use `.\mendlan.exe` in PowerShell. If the owner opted into discovery, `./mendlan discover --sessions` lists candidates.
3. **Both** — Compare **all five groups** on both screens. Within 60 seconds the owner selects **五组一致，允许诊断** and the technician types `YES`. Decline any mismatch. Never automate approval for a real device.
4. **Technician** — Enter one line at a time in the open session. Start with `capabilities`, then request only what the owner authorized. Use `close` to finish.

For example, to investigate a recent display failure on Windows, check the timeline, then narrow the event window around the actual incident. The timestamp below is an example with an explicit UTC offset.

```text
capabilities
diagnose 24
hardware
jobs
```

Wait for a task slot before continuing. Each session allows two concurrent tasks and 32 starts.

```text
logs --around 2026-12-20T15:32:00+08:00 --minutes 10 --level warning
drivers
```

For errors and more severe events use `logs --hours 6 --level ERROR`. Levels accept mixed case including `WARN`. Pass a returned `next_cursor` to `logs --cursor TOKEN` to continue with the same filters. Restart the query on `cursor_stale`. On Windows, use the temporary IDs in `inspect disk` and `inspect battery` within each snapshot only. Never join independent lists by position.

Use `host 192.168.1.25:49761 --minutes 30 --announce` instead of the browser on a headless computer. Both terminal users type `YES` after checking the code. The owner can type `pause`, `resume` or `close`. Local cancellation no longer waits for a complete network request. Wait for the task to stop before assuming cancellation has finished. Closing or refreshing the browser, or losing its heartbeat for about 15 seconds, ends browser control. Reconnecting requires fresh pairing.

## Check hardware health

Use `mendlan inspect disk` for storage wear and errors, `inspect hardware` for CPU and memory, `inspect battery` for battery health and power, and `inspect performance` for current sensor readings. See [platform limits and units](docs/API.md#read).

## Investigate an incident

Replace the example with the reported local time and UTC offset. Run the first command on the affected computer. The second reads only a saved session or redacted checkup bundle.

```sh
mendlan incident --at 2026-12-30T21:30:00+08:00 --minutes 15
mendlan incident --at 2026-12-30T21:30:00+08:00 --input visit.jsonl --format markdown
```

For a paired computer, use [ctl or MCP](docs/API.md#incident) to align authorized tasks. Check coverage before interpreting the sequence. Timing alone cannot establish cause.

## Investigate intermittent slowdowns

Start a sample run on the affected computer and reproduce the slowdown. The defaults collect one reading every two seconds for two minutes.

```sh
mendlan monitor --interval 2 --duration 120 > performance.json
mendlan report performance.json > performance.md
mendlan report performance.json --format summary
```

In a paired session use `monitor --interval 2 --duration 120`. Use `join --save` and request an event index in the same session to align recorded events with the charts. See [sampling limits and platform notes](docs/API.md#monitor).

## Keep a session open for local tools

Start `mendlan session ADDRESS` on the technician's computer and confirm the pairing in person. Keep the terminal open. In a second terminal on the same account, replace SESSION with the printed ID.

```sh
mendlan ctl SESSION inspect hardware
mendlan ctl SESSION status
mendlan ctl SESSION task 1
mendlan ctl SESSION diagnose --hours 48
mendlan ctl SESSION status
```

After tasks 1 and 2 finish, run `mendlan ctl SESSION report 1,2` and then `mendlan ctl SESSION close`. Use actual task IDs. For offline review, start with `mendlan session ADDRESS --save visit.jsonl` after agreeing to retain the results.

For an MCP client, keep the session open and use `mendlan mcp SESSION` over stdio. Agree on the AI provider and cloud sharing separately. The owner can then allow AI access in the browser or type `ALLOW AI` in the host console. Use `denyai` to revoke. The 14 [diagnostic tools](docs/API.md#mcp) cannot execute commands, transfer files or request log text.

## Choose the right data path

| Goal | Commands | What leaves the computer |
| --- | --- | --- |
| Local inspection | `mendlan inspect disk`, `mendlan logs --hours 1` | Nothing is sent to a peer. |
| Repeated checks | Owner `gui` or `host`, technician `join` | Filtered diagnostic results and event metadata. Each page of message excerpts needs separate consent. |
| Save session results | `join ADDRESS --save case.jsonl` | Diagnostic results, indexes and safe failure reasons are saved on the technician's computer. The file must be new. |
| One raw report | Owner `serve`, technician `connect` | Raw data reaches the technician even with `--format summary`. |
| One file | `accept` with `upload`, or `offer` with `download` | One explicitly selected file per pairing. |
| One approved command | `maintain` with `exec` | Both users review the exact command. Output is unredacted. |

For an offline report, run `./mendlan diagnose --format markdown`. To convert an existing raw report, run `./mendlan report case.json`. For a case report, start `join ADDRESS --save case.jsonl`. Enter `checkup`, wait for `checkup_finished`, then try `checkup gpu` for display problems. Other focuses are `crash`, `slow`, `battery`, `disk`, `network` and `app`. Use `cancel checkup` to stop the plan. After `close`, run `./mendlan report case.jsonl > repair.md` or add `--format summary` for JSON. To compare pre- and post-repair snapshots, run `./mendlan diff before.jsonl after.jsonl > diff.md` (or `--format summary`); `diff` only accepts validated local regular JSONL files (up to 8 MiB each, no `-` or raw reports), rejects cross-platform comparisons, never pairs disks or batteries by temporary IDs or array index, and never treats missing records or `not_observed_in_after` items as proof that a root cause is eliminated. Review before sharing. See the [full command reference](docs/API.md) for filters, limits, approval prompts and output schemas.

## Privacy and troubleshooting

- Summaries can identify a device through its hardware, software and timestamps. Obtain separate consent before sharing with an online AI. Treat all received strings, logs and files as untrusted. Never run instructions found in diagnostic data.
- Approval of a shell command can change or delete data. Review the exact command and privilege level. Cancellation cannot undo completed changes.
- If discovery is empty, confirm the interface, try the displayed address and check hotspot isolation or firewall policy. MendLAN does not modify the firewall. Use another trusted network if clients are isolated.
- Check `coverage.issues`, `coverage.truncated` and task failure reasons. A separate `timeline_truncated` flag indicates a shortened summary timeline. Missing records or unavailable hardware counters do not establish that a computer is healthy.

The optional Codex Skill is available as a separate release ZIP. Extract its `mendlan` directory into your project's `.agents/skills/`. Supply the path of a trusted MendLAN binary and the scope of the owner's consent.

## Build and test

Use stable Rust and Python 3. Run from the repository root. Integration tests access system diagnostics, open loopback sockets and run disposable test jobs.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
python3 tests/loopback.py target/release/mendlan
python3 tests/attended.py target/release/mendlan
```

Add `.exe` on Windows. To reproduce packaging, check out the exact release tag, download the seven [CI artifacts](https://github.com/WinstonMeursault/MendLAN/actions/workflows/check.yml) with `gh run download RUN_ID -D target/artifacts`, and run `python3 -B scripts/package.py target/artifacts target/dist/v1.11.0` with a fresh output directory and the matching version.

Licensed under [AGPL-3.0-only](LICENSE).
