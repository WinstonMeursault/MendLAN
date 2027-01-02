# MendLAN v1.11.0 CLI and session API

[English guide](../README.md) | [中文 API](API.zh-CN.md)

This reference covers the public executable, interactive inputs and JSON output. The owner's loopback HTTP interface is private. For a first connection see the [quick start](../README.md#first-session).

[Syntax](#syntax) / [Pairing](#pair) / [Diagnostics](#read) / [Logs](#logs) / [Session](#session) / [Approvals](#approve) / [Files](#files) / [Results](#results) / [MCP](#mcp) / [Monitor](#monitor) / [Incidents](#incident)

<a id="syntax"></a>

## 1. Invocation

Run `./mendlan` on macOS/Linux or `.\mendlan.exe` in PowerShell. Examples use `mendlan` on PATH. Replace uppercase parameters, omit optional brackets, and choose one alternative separated by `|`. Prompts such as `YES` and `RUN` are literal, case-sensitive input.

```text
mendlan
mendlan -h
mendlan --help
mendlan -V
mendlan --version
mendlan help [COMMAND]
mendlan COMMAND -h
mendlan COMMAND --help
mendlan info
```

Running without arguments opens `gui`. Short and long help show usage. Replace COMMAND with a top-level command such as `logs`. Version prints the package version. `info` prints local OS and Rust architecture separated by a space, e.g. `macos aarch64`. The archive calls that architecture `arm64`.

ADDRESS is a numeric socket address such as `192.168.1.25:49761` or `[fd00::25]:49761`. Listen on one address belonging to this machine. Wildcard binds are rejected. Listener port 0 requests a free port. Use the actual printed port on the other end. Use `127.0.0.1` only for local tests. Quote shell paths with spaces. A path is always local to the process receiving that argument.

<a id="pair"></a>

## 2. Pairing and discovery

```text
mendlan gui [--no-open]
mendlan host ADDRESS [--minutes N] [--announce]
mendlan join ADDRESS [--save PATH]
mendlan discover [--interface IPV4] [--seconds N] [--sessions]
```

| Command | Behavior |
| --- | --- |
| `gui` | Owner. Opens a private browser page on 127.0.0.1. `--no-open` only prints the URL. Keep the terminal open. Never share that URL. Select an interface and duration, optionally enable discovery, then start waiting. The page must connect within 120 s. Refresh, close or heartbeat loss for about 15 s ends control. |
| `host` | Owner. Accept one attended session. `--minutes` is 1–120, default 30, starting after pairing. `--announce` advertises while waiting. Without it, provide the address manually. |
| `join` | Operator. Receive JSON Lines and type commands on stdin. `--save` creates a new local JSONL file after initial status validation. Existing files are refused. See [Results](#results). |
| `discover` | Operator. Passive listening for `serve` announcements by default. `--sessions` selects `host` and GUI sessions. `--interface` is the operator's IPv4, default `0.0.0.0`. `--seconds` is 1–15, default 3. Output is a JSON array of candidate addresses. |

Start the owner first. After connecting, compare all five groups in person. Each terminal user enters `YES` within 60 seconds. The GUI owner selects **五组一致，允许诊断**. Refuse a mismatch or an unexpected peer. Pair separately for each one-shot operation. Announcements use UDP 49760 on IPv4 and stop on connection. They do not prove identity. An empty list can indicate filtering or hotspot isolation. Use the owner's address directly, including for IPv6.

```sh
mendlan host 192.168.1.25:49761 --minutes 20 --announce
```

On the operator's computer, verify the candidate before joining.

```sh
mendlan discover --sessions --interface 192.168.1.30 --seconds 5
mendlan join 192.168.1.25:49761 --save case.jsonl
```

<a id="read"></a>

## 3. Diagnostic reports and snapshots

```text
mendlan diagnose [--hours H] [--format summary|markdown]
mendlan serve ADDRESS [--announce]
mendlan connect ADDRESS [--hours H] [--format summary|markdown]
mendlan report INPUT [--format summary|markdown]
mendlan diff BEFORE AFTER [--format summary|markdown]
mendlan incident --at TIME [--minutes M] [--input PATH] [--format summary|markdown]
mendlan inspect TOPIC
```

- `diagnose` collects locally. `serve` waits for one diagnostic request. `--announce` makes it visible to plain `discover`. The operator runs `connect`. The owner may press Enter to revoke during collection. Network reports are limited to 4 MiB. H is 1–720 hours, default 24.
- Both `diagnose` and `connect` default to **raw JSON**, including event messages. With `connect`, raw data crosses the network even if the operator formats it locally. Use attended `diagnose` to send only a summary.
- `--format summary` emits filtered JSON. `--format markdown` emits a Chinese Markdown report. `report` converts one existing raw report, up to 8 MiB, default Markdown. INPUT is a local path or `-` for stdin. Alternatively supply one monitor JSON file, an offline checkup bundle or one JSONL file from `join --save`. Summaries and Markdown are not valid inputs.
- `inspect` returns one JSON object with `topic`, `platform`, `collected_utc` and topic fields. Budget 25 seconds, maximum 20 KiB. Check `issue`, `issues`, missing and null values. A failed local query returns `topic` and `error` and exits nonzero.

```sh
mendlan diagnose --hours 12 --format summary
mendlan diagnose --hours 1 | mendlan report - --format markdown
mendlan report case.json --format summary
mendlan report case.jsonl > repair.md
mendlan report case.jsonl --format summary
mendlan diff before.jsonl after.jsonl --format summary
mendlan diff before.jsonl after.jsonl > diff.md
mendlan inspect disk
```

Use one session per JSONL file with up to 32 rows, at most 65535 bytes per line and a final newline. Duplicate IDs, mixed sessions, conflicting platforms, malformed records and detected sensitive data are rejected. Verify the origin of legacy files yourself. Same-platform legacy inputs cannot be attributed reliably. Summary JSON contains `platform`, `legacy_unverified` and file-ordered `records` with task ID, kind, focus, status, record time, filtered `data` and recomputed `guidance`. Unknown providers and limitations are grouped. Missing failures and timestamps are never inferred. Save time is distinct from incident time.

- Available since v1.6, `diff` compares two strictly validated offline checkup bundles (`bundle_version: 1`) or session JSONL files from `join --save` or `session --save`. `BEFORE` and `AFTER` must be local regular files up to 8 MiB each (`-` and symlinks are rejected); raw unredacted reports, summary JSON, standalone `monitor` JSON, and malformed or sensitive inputs are rejected. Default output is Chinese Markdown (`# MendLAN 对比报告`); `--format summary` emits compact comparison JSON (`platform`, `legacy_unverified`, `before`/`after` metadata, `warnings`, `limitations`, `guidance`, `topics`).
- Cross-platform comparisons (e.g., `windows` vs `linux`) are rejected. Missing `session` on either side sets `legacy_unverified: true` and warns that the report cannot verify whether both files came from the same device (`无法核实是否来自同一设备`). Identical non-empty `session` IDs add `"same_session"` to `warnings`; missing platform fields add `"platform_unverified"`.
- Except for logs, when the same `kind` has multiple `completed` rows in one file, `diff` deterministically selects the last `completed` row, retains its `before_id`/`after_id`, and notes `"multiple_snapshots_used_latest"` (plus `"later_attempt_failed"` if a later attempt failed or was cancelled). Single-sided, failed, cancelled, truncated, or issue-flagged items are reported explicitly and never inferred as recovered.
- Cross-snapshot pairing by temporary IDs (`disk_id`, `partition_id`, `volume_id`, `battery_id`) or array index is forbidden. `disk` computes the system volume free-space delta only when each side has a unique system volume (one `system: true` volume, or Unix `system_volume_bytes` + `free_bytes`); otherwise it records `"disk_volumes_unpaired"`. `battery` computes full-charge capacity, health percentage, and cycle deltas only when each side has a single battery with matching capacity units (`mwh`/`uwh`/`mah`/`uah`) and no `battery_links_partial`; otherwise it records `"battery_unpaired"`.
- Confirm both files came from the same device. `reboot_likely` requires both device collection times, consistent boot times and a second boot more than one second after the first sample. Check event history for confirmation. Only recognized release formats are retained.
- Unavailable SMART readings, incomplete driver problem lists and limited diagnostic event coverage produce `null` for affected counts and deltas. A complete observation with no problems yields `0`.
- Since v1.6.1, check for `null` before reading a disk health breakdown or a volume count. Missing free space suppresses the low-space count. A missing health provider does not invalidate known volume readings.
- `diagnose_scope_mismatch` means diagnostic sources or window lengths differ or cannot be verified. Event and finding counts remain visible when known, with null deltas and affected guidance under `not_comparable`. Driver limits, missing GPU data and a capped timeline alone do not invalidate event totals.
- `monitor_plan_mismatch` means the sampling intervals or durations differ. Peaks and missing counts remain visible without their deltas. Match both settings and reproduce the same workload for a useful comparison.
- Logs use the latest completed query per channel, source, event ID set, severity, window duration, page and page size. Unmatched scopes, sources redacted to `other`, pagination and truncated results trigger `logs_not_comparable`.
- `guidance` groups changes into `new`, `persisting`, `not_observed_in_after` and, for insufficient evidence, `not_comparable` (not triggering in the post-repair sample does not by itself prove the root cause is eliminated; incomplete `before_status`/`after_status` is flagged separately). `topics` covers 10 fixed topics: `system` (including `boot_utc` changes and filtered version fields), `hardware`, `drivers`, `disk`, `battery`, `performance` (marked `single_snapshot_only`), `crash`, `network`, `diagnose` (`findings` by `(source, id)` and `latest_utc`), and `monitor` (7 metrics `high` peaks and `missing` counts, `gap_slot_count`, `events_truncated`, and `sample_issues`).

For one remote report, start the first line on the owner and the second on the operator.

```sh
mendlan serve 192.168.1.25:49761 --announce
mendlan connect 192.168.1.25:49761 --hours 24 --format summary
```

| TOPIC | What to look for |
| --- | --- |
| `system` | Build and boot time. Firmware when available on Windows or Linux. |
| `hardware` | Filtered CPU, GPU and memory. Windows may add GPU driver versions, board and memory modules. |
| `drivers` | Windows problem codes (up to 24) and selected drivers (48). Unix counts loaded modules and lists up to 48 versions. |
| `disk` | Capacity and free space. See Windows links below. Mac checks system volume SMART when available. Linux reads available NVMe counters. |
| `battery` | Charge, cycle count, design and full capacities where available. Compare the same battery and units only. |
| `performance` | CPU, memory and disk snapshot. Mac disk sampling uses the first disk. |
| `crash` | Windows checks up to 16 WER bugchecks in 720 hours plus dump metadata. A seventeenth match sets `bugchecks_truncated` and `bugchecks_limit`. For truncated lists or older 16-row lists without the flag, `diff` returns a null total and delta with `bugchecks_incomplete`. Mac counts .panic files and Linux counts .crash files. No dump contents. |
| `network` | Counts interfaces and addresses and checks gateway and DNS configuration separately for IPv4 and IPv6. No address values or probes. |

Windows hosts advertise `device_links`. Within one `inspect disk` snapshot, match `volumes[].partition_ids` to `partitions[].partition_id`, then use `disk_id` to find `physical_disks` and matching health entries in `disks`. Spanned volumes may reference multiple partitions. Attribute SMART only when present on that physical disk. In `inspect battery`, each `batteries[]` entry has a temporary `battery_id` and may include `charge_percent`, `design_mwh`, `full_mwh` and `cycles`. IDs expire with the snapshot. Check `disk_links_partial`, `disk_links_unavailable`, `disk_topology_changed` and `battery_links_partial`. Missing values are unknown. Never pair legacy arrays by index.

### Network configuration in v1.11

Use `mendlan inspect network` locally. In a session use `inspect network` or `checkup network` to include drivers. MCP clients can call `mendlan_inspect` with `{"topic":"network"}`.

- `interface_count` counts distinct interface names seen by the OS, including loopback. `ipv4_count` and `ipv6_count` count address entries excluding loopback, unspecified, multicast and IPv4 limited broadcast. `private_ipv4_count`, `link_local_ipv4_count` and `link_local_ipv6_count` are subsets. Virtual adapters can contribute. Names, addresses and MACs are omitted.
- `ipv4_gateway_configured` and `ipv6_gateway_configured` check Windows adapter gateway settings or Unix default routes. The older `gateway_configured` covers either family on Windows and only IPv4 on Unix. Prefer the family flags. Linux uses the visible /proc route tables.
- `ipv4_dns_configured` and `ipv6_dns_configured` describe resolver address families. `dns_configured` covers either family. Local stubs count. A configured resolver does not prove DNS works or indicate which record types it can resolve.
- Check `issues` for `gateway_unavailable`, `ipv6_gateway_unavailable` or `dns_unavailable`. Missing values are unknown. `diff` compares counts and flags when present on both sides. Reports flag missing host addresses or link-local-only configurations. No external traffic is sent to verify connectivity.

### Crash evidence in v1.10

Run `mendlan inspect crash`, or use `checkup crash` in a session. Use `incident` to align observations with a symptom time.

- Windows `bugchecks[]` retains numeric `code`. Common codes include a [Microsoft stop name](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-code-reference2) in `stop_name` (278 / 0x116 gives VIDEO_TDR_FAILURE). Unmapped codes have no name. For positive 32-bit codes, `observed_count` counts matching rows in that snapshot, including rows outside the incident window. Do not sum it across rows. Imported labels and counts are recomputed.
- `crash_files[]` lists the newest 16 available modification times (`time_utc`) with `file_type` of `minidump`, `panic` or `crash`. Windows can add one `memory_dump` for MEMORY.DMP. File inventory has no 720-hour cutoff. `crash_files_limit` indicates extra files and `dump_metadata_unavailable` signals incomplete metadata. No paths or file contents are collected in the result.
- In `incident`, distinguish `crash_file` timestamps from `bugcheck` events. One failure may produce multiple observations. A stop name alone cannot identify a faulty component.

### Hardware health readings in v1.9

Use `mendlan inspect TOPIC`, the paired session, `ctl SESSION inspect TOPIC`, `mendlan_inspect` or a checkup. Update the host to collect these fields and the operator to retain them. Availability depends on hardware, drivers and permissions. Missing or null means unknown. Explicit zero is a reading. One snapshot cannot establish a fault or throttling.

| Topic | Fields and limits |
| --- | --- |
| system | Windows and Linux may report `firmware_date` (YYYY-MM-DD) and `uefi`. Linux reports true only when EFI is visible. This does not establish Secure Boot status. |
| hardware | `physical_cores`, `logical_processors`. Windows adds `memory_slots`, `memory_modules_installed` and up to 16 `memory_modules` with bytes, configured speed as reported by WMI, numeric smbios_type and form_factor codes. Firmware counts may include soldered memory. Windows and Linux NVIDIA may expose `gpu_driver_versions`. Do not pair versions to models by position. |
| disk | Look in `disks[]` for nvme, temperature_c, power_on_hours and wear_percent (endurance consumed). Windows queries the first four storage objects for reliability including read_errors_uncorrected and write_errors_uncorrected. Linux uses kernel temperature readings and, when installed and permitted, `/usr/sbin/smartctl -A -j` for NVMe data including media_errors, unsafe_shutdowns and the critical_warning bitmask. Namespaces may share controller counters. reliability_partial denotes missing readings. Counters may be available even when SMART failure prediction is unsupported. macOS retains system volume SMART status. |
| battery | `health_percent` is full divided by design capacity for one pack in matching units, without clipping at 100%. Look for voltage_mv, battery_power_mw (positive charging, negative discharging, estimated from voltage and current on Mac), and external_power when available. Use batteries[] on Windows and Linux and top-level fields on Mac. Battery power differs from total system consumption. |
| performance | cpu_frequency_mhz uses Windows processor total or Linux CPU0. Linux can report the highest cpu_temp_c from recognized CPU drivers and up to 16 fan_rpm readings without inferring location. GPU readings use monitor providers and fields gpu_provider, gpu_percent, vram_used_bytes, gpu_temp_c and gpu_power_w. Sampling may wake a discrete GPU. Apple typically exposes utilization only. |

Wear at 100% or higher, critical warnings, media errors or uncorrected errors prompt backup and review. Cumulative counters do not establish the cause of an incident. No automatic installation, elevation or device writes.

### Offline checkup bundle

No pairing or internet is needed. Run `mendlan checkup` locally or choose **Check this computer offline** in the owner console. The browser uses loopback. Offline checks and remote assistance cannot run together. Expand **View exact export contents**, then choose **Download redacted bundle** after review. Cancel or clear the checkup to discard the in-memory copy. Downloads remain on disk.

The page starts in Chinese. Select English at the top right. Colors follow the system. Use Tab to move focus and Enter or Space for buttons. The interface list favors active LAN addresses using status, address type and name hints. Virtual adapters remain selectable. The console shows the OS, architecture, available threads, version, current tasks, permissions and five recent owner actions. The action list retains only time and category until the session ends.

```text
mendlan checkup [--export PATH]
mendlan checkup --export "offline case.jsonl"
mendlan report "offline case.jsonl" --format summary
mendlan report "offline case.jsonl" > repair.md
```

The local command runs all eight snapshots and a 24-hour diagnosis in sequence. Focused checks are available in `join`, `ctl` and MCP. Progress goes to stderr. Stdout contains the full JSONL preview. No file is created by default. `--export PATH` also saves those same bytes during that run. Use an existing parent directory, a new filename and no `..` path components. Running again takes new samples. You can pipe stdout into `mendlan report -`.

The single UTF-8 file uses v1.2 rows with `bundle_version: 1` on every line. The nine ordered records are system, hardware, disk, battery, performance, drivers, crash, network and diagnose. IDs run from 1 to 9 with focus basic. Failures retain a reason. The 8 MiB total limit, 65535-byte row limit and final newline apply. Unknown versions, mixed sessions, missing rows and incorrect order are rejected. Reading the file never extracts archives or follows embedded paths. Bundles omit log messages, command output, device serial fields and dump files. Review models and timestamps before sharing as these may still identify a computer.

<a id="logs"></a>

## 4. Log queries

Run locally with the executable prefix. In an attended session start directly with `logs`. Select one window. Without a window the owner queries the last 24 hours.

```text
mendlan logs [--hours H] [FILTERS]
mendlan logs --from START --to END [FILTERS]
mendlan logs --around TIME [--minutes M] [FILTERS]

mendlan logs --cursor TOKEN [--messages]
FILTERS = [--channel system|application] [--source NAME] [--id N[,N...]]
          [--level critical|error|warning|info|all] [--page P] [--limit L] [--messages]
```

| Parameter | Behavior |
| --- | --- |
| `--hours H` | 1–720. Relative windows require page 1. |
| `--from START --to END` | Up to 30 days. Dates are whole UTC days including END. RFC 3339 timestamps require Z or an offset and exclude END. Earliest year 1970, latest end year 9998. |
| `--around TIME --minutes M` | Offset timestamp with 1–1440 minutes on each side, default 10. |
| `--channel` | Windows `system` (default) or `application`. Unix supports only `system`. |
| `--source` | Exact name, ASCII case-insensitive match. 1–96 ASCII letters, digits, spaces or `._-()`, no outer spaces. Use double quotes around names with spaces. Unix accepts only `kernel`. |
| `--id` | Windows only. Up to 16 comma-separated integers in 0–65535. No spaces. Match any listed ID. Other filters apply together. |
| `--level` | Minimum severity, inclusive. See the table below. |
| `--cursor TOKEN` | Supply the previous `next_cursor` alone. Repeat `--messages` for text pages. Omit all time, page and filter flags. |
| `--limit L --page P` | L is 1–20, default 10. P starts at 1. The first row must be within the first 500 matches. With L = 7, page 72 can return the final three rows. |
| `--messages` | Include sensitive message excerpts. No extra prompt locally. Remote access requires separate approval for this page. |

Levels are case-insensitive. `WARN` means `warning`. Responses use canonical lowercase names. Smaller numbers indicate higher severity.

| `--level` | Included levels |
| --- | --- |
| `critical` | Critical (1) |
| `error` | Critical and error (1–2) |
| `warning` (default) | Critical, error and warning (1–3) |
| `info` | Critical through information (1–4) |
| `all` | Every level available from this source |

Windows filters at source. Linux kernel journal priorities 0–2, 3, 4, 5–6 and 7 map to 1, 2, 3, 4 and 5. Mac kernel Fault, Error, Default/Info and Debug map to 1, 2, 4 and 5. Mac has no separate warning class and reports `warning_level_unavailable` for WARN, INFO and ALL. Debug requires ALL and depends on retention. Both Unix platforms use ID 0. Only `logs` accepts the threshold. `diagnose` keeps its existing scope including Windows restart context.

```sh
mendlan logs --hours 6 --level ERROR
mendlan logs --around 2026-12-20T15:32:00+08:00 --minutes 10 --level warning
mendlan logs --from 2026-12-20 --to 2026-12-22 --page 2 --limit 20
```

Windows examples. The event source must exist on the owner.

```text
logs --channel application --source "Application Error" --id 1000,1001 --level info
logs --source nvlddmkm --hours 72
logs --from 2026-12-20T00:00:00+08:00 --to 2026-12-21T00:00:00+08:00 --id 41,6008
logs --around 2026-12-20T15:32:00+08:00 --minutes 2 --limit 1 --messages
```

Read `query` for the resolved UTC window, then `events` newest first. Each row includes `time`, `source`, `id` and `level`. Message requests add `message` and `message_truncated` (about 680 encoded JSON bytes per excerpt). The result limit is 20 KiB. Inspect `issues`, `truncated`, `has_more` and `next_page` separately. For manual `--page` requests, use the exact previous `query.from` and `query.to` with the same filters and page size. Each page rereads live logs. If `scan_limit`, `page_limit` or `events_partial` appears, shorten the window. Empty results do not rule out a fault.

Prefer `logs --cursor TOKEN`. Replace TOKEN with the last non-null `next_cursor` for the same computer. For text use `logs --cursor TOKEN --messages` with fresh approval each time. This pins the resolved window, filters, size and text mode, then rechecks the returned index prefix and the next record. An empty page with `cursor_stale` means restart at page one. Cursors contain filters and carry no text or grants. The 500-row cap still applies. Fall back to fixed windows and page numbers if `log_cursor` is absent. Without `log_levels`, older Unix hosts may only return warnings or higher.

<a id="session"></a>

## 5. Attended session input

After pairing, type one line at a time **without** the executable name. Keep stdin open. Do not add CLI-only options. The GUI presents owner controls as buttons.

| Who | Line | Effect |
| --- | --- | --- |
| Both | `status`, `jobs` | Show remaining time, permissions, pending requests and task states. Completed results are delivered only once. |
| Operator | `checkup [FOCUS]` | Start one read-only plan from the table below. |
| Operator | `cancel checkup` | Drop queued steps and request cancellation of active plan tasks. |
| Operator | `capabilities` | Same status event. Check `protocol`, `version`, `inspect` and `logs`. |
| Operator | `diagnose`, `diagnose H` | Filtered summary, default 24 hours, 1–720. No raw mode or `--hours` here. |
| Operator | `inspect TOPIC` or `TOPIC` | Any of the eight [snapshot names](#read), e.g. `disk`. |
| Operator | `monitor [--interval S] [--duration D]` | [Sample performance](#monitor) and return one series on completion. |
| Operator | `logs [OPTIONS]` | All [log options](#logs). For sources with spaces use `--source "Application Error"`. Use shell help outside the session. |
| Both | `cancel ID` | Cancel one running task using its numeric task ID. |
| Owner | `pause` | Cancel all work, clear pending decisions and suspend new work. |
| Owner | `resume` | Restore read-only service. Command review stays disabled. |
| Owner | `review` | Accept command proposals while unpaused. Each needs approval. |
| Owner | `readonly` | Revoke command review and pending log grants. Stop commands and message tasks. Ordinary diagnostics continue. |
| Both | `close` | End the session. New connections need fresh pairing. |

At most two tasks run concurrently and up to 32 can start per session. Busy requests are rejected immediately. Owner pause, revocation and cancellation run locally even while the peer is silent or a frame is incomplete. A task in `cancelling` is still stopping. Wait for `cancelled`. A failed task can carry a safe `reason` in `status.tasks`. Expiry, EOF or disconnection also ends the session. File transfer requires its own pairing. Protocol 1 supports optional capabilities. A v1 operator accepts legacy status without a version if the basic layout is valid. Unknown explicit revisions terminate the connection. Never infer operator permissions from a version number.

### Checkups and focused plans

Enter these lines in a v1.2 or newer `join` client. Run one plan at a time. Each step consumes a normal task slot. Keep stdin open until `checkup_finished`. Owner pause cancels running steps. Resume continues pending steps without retrying cancelled ones. Use `cancel ID` to stop a single task. Plans never propose commands, transfer files or request log text.

| Input | Checks in order |
| --- | --- |
| `checkup` | system, hardware, disk, battery, performance, drivers, crash, network, diagnose 24 |
| `checkup crash` | crash, diagnose 72, drivers |
| `checkup gpu` | hardware, drivers, diagnose 48 |
| `checkup slow` | performance, disk, hardware |
| `checkup battery` | battery, performance |
| `checkup disk` | disk, diagnose 72 |
| `checkup network` | network, drivers |
| `checkup app` | `logs --channel application --hours 24 --level info --id 1000,1001,1002 --limit 20`, crash, performance |

The application channel is Windows-only. Unsupported checks are skipped. Check older hosts for missing capabilities. Configuration alone cannot confirm connectivity. The operator emits `checkup_started`, `checkup_progress` and `checkup_finished` with `focus` and `total`. Progress and final events include `finished` (ended or skipped), `limited` (partial, failed, cancelled or skipped) and `cancelled` (whole-plan cancellation requested). Completed steps include the task ID and `guidance` separating observations, hypotheses and suggestions. Screening thresholds include CPU ≥90%, free memory or volume space <10% and full battery capacity below 80% of design for the same battery. A single sample cannot establish a cause.

<a id="approve"></a>

## 6. One-page log consent and command approval

**Message page.** The owner sees the resolved window, channel, filters, page, limit and task ID. Enter `SHARE ID` or `denylogs ID` within 60 seconds, or use the GUI. One decision covers one page. No command review is required. The next page requires fresh permission. A grant cannot be reused after denial, cancellation or timeout.

**Attended command.** The owner enters `review`. The operator submits `exec LINE`, for example `exec echo ready`. The remainder of the line is the actual shell command. Do not quote the entire line as a single argument here.

| Stage | Standard user | Already elevated |
| --- | --- | --- |
| Owner approves the exact proposal | `RUN TICKET` | `RUN ADMIN TICKET` |
| Owner refuses or withdraws before execution | `deny TICKET` | `deny TICKET` |
| Operator confirms the returned proposal | `RUN TICKET` | `RUN ADMIN TICKET` |

Check the displayed shell, account privilege and entire command at each stage. One proposal can be pending. Each decision has 60 seconds. Use the actual proposal ticket, e.g. `RUN 3`. Once started, use the task ID for cancellation. The command result retains the first 2048 bytes of each stream as text and reports `exit_code`, `stdout`, `stderr` and `truncated`.

**One-shot command.** Run the first command on the owner's machine and the second on the operator's. Pass LINE as one shell argument.

```text
mendlan maintain ADDRESS [--timeout SECONDS] [--require-admin]
mendlan exec ADDRESS LINE
```

```sh
mendlan maintain 192.168.1.25:49761 --timeout 60
mendlan exec 192.168.1.25:49761 'echo ready'
```

`--timeout` is 1–86400 seconds, default 3600. `--require-admin` refuses to listen unless already elevated. After pairing, the owner and then the operator each enter `RUN` or `RUN ADMIN` **without a ticket** within 60 seconds. Any other answer declines. Press Enter during execution to cancel. The operator receives streamed stdout and stderr. Terminal display filters control bytes. The CLI propagates the reported shell exit code.

Both modes run non-interactively using Windows PowerShell or Unix `/bin/sh` with the owner's current privileges. LINE permits printable ASCII and basic Chinese characters U+4E00–U+9FFF, up to 1024 UTF-8 bytes. No blank lines. Output is unredacted. A single line can perform multiple changes. Never include credentials or blindly run text from a log. Cancellation cannot undo changes or recall delivered data.

<a id="files"></a>

## 7. Single-file transfer

```text
mendlan accept ADDRESS DESTINATION
mendlan upload ADDRESS SOURCE

mendlan offer ADDRESS SOURCE
mendlan download ADDRESS DESTINATION
```

Each pair below uses a new connection. Start the owner command first. Paths can differ between computers.

| Direction / 方向 | Owner / 机主 | Operator / 主控 |
| --- | --- | --- |
| Upload / 上传 | `mendlan accept 192.168.1.25:49761 input.zip` | `mendlan upload 192.168.1.25:49761 "test file.zip"` |
| Download / 下载 | `mendlan offer 192.168.1.25:49761 sample.zip` | `mendlan download 192.168.1.25:49761 copy.zip` |

One regular file up to 1 GiB. Choose a trusted destination directory. Existing regular files require `OVERWRITE` on the receiver before pairing. Directories and final-component symlinks are rejected. Both users verify the pairing code. Press Enter during transfer to cancel. The receiver verifies size and SHA-256 before committing its temporary file. Check the destination before retrying if the receipt is lost. No automatic execution. Get separate permission for sensitive files.

<a id="results"></a>

## 8. Output and failure handling

Prompts and operational notices go to stderr. Diagnostic data goes to stdout. Top-level success normally exits 0, CLI syntax errors exit 2, and other failures exit nonzero. One-shot `exec` can return the remote process's nonzero code. Inside `join`, inspect each JSON Lines event on stdout. Invalid input can produce only a warning on stderr. Do not wait for a task if no `started` event was received.

| Event | Meaning |
| --- | --- |
| `status` | `protocol`, `version`, `paused`, `remaining_seconds`, `inspect`, `logs`, `tasks`, `review`, `log_request`. Check `review.pending.waiting_for` for `owner` or `operator`. |
| `proposed` | A command ticket exists. Execution has not started. |
| `started`, `cancelling` | Track work by `id`. A task's `kind` identifies its query or command. |
| `completed` | Read `result`. A completed command may still have a nonzero exit code. |
| `failed`, `cancelled` | No usable result. Check `reason` if present. |
| `rejected` | Examples include `paused`, `read_only`, `busy`, `session_limit`, `unsupported`, `invalid_log_query`, `pending_review`, `pending_log_review`, `not_approved`, `not_running` and `invalid_request`. |
| `closed` | Session ended normally. A lost connection may end the stream without this event. |

Illustrative events with shortened fields follow. Other tasks can complete between these lines.

```jsonl
{"event":"started","kind":"disk","id":2}
{"event":"completed","kind":"disk","id":2,"result":{"topic":"disk","issues":["smart_unavailable"]}}
{"event":"rejected","reason":"read_only"}
```

- Collection failures include `component_missing`, `access_denied`, `timeout`, `unsupported`, `invalid_data`, `result_too_large`, `cancelled` and `collection_failed`. Inspect the available data before requesting more access.
- In v1.0.1, raw reports, summaries and log pages add `coverage`. Read `source` (system, application, kernel or unknown), `from`, `to`, `count` (returned events, not total matches), `truncated` and `issues`. Reports also include `driver_count`. Absence of truncation does not imply access or complete retention. The top-level page `truncated` also flags other issues. Check `message_truncated` per excerpt.
- `events_limit`, `drivers_limit`, `restart_candidates_limit`, `before_limit` and `after_limit` flag overflow beyond 100 regular events, 512 drivers, 64 Windows restart candidates and 50 rows on each side. Windows filters candidate sources and IDs first. `timeline_truncated` only describes the 64-row summary display. The v1 wire layout is unchanged. Use the new `report` to open raw JSON with `coverage`. Older readers may reject this field. When reading old files, unreported limits cannot be reconstructed.
- A raw report contains `start`, `end`, `system`, `drivers`, `events`, `issues` and derived `restart_evidence`. A summary contains `platform`, `start_utc`, `end_utc`, `hardware`, `driver_count`, `event_count`, `findings`, `timeline` and `issues`. Each `event_index` refers to a zero-based row in that particular raw report. The timeline retains the latest 64 recognized rows.
- `--save` writes `id`, `kind`, `result`, `event`, a random `session` ID and operator save time `recorded_utc` for summaries, performance series, snapshots and indexes. Plan tasks include `focus`. Failed and cancelled read-only tasks have a safe reason and null result. Commands, text pages, unstarted requests and detected sensitive data are excluded. Errors can stop saving while the session continues. Keep stderr visible. Raw stdout is more sensitive than this file. Filtered results can still identify a computer. Obtain separate consent before sharing with a cloud service.

<a id="mcp"></a>

## 9. Foreground operator sessions and MCP

Start `gui` or `host` on the owner's computer. On the operator computer run `mendlan session 192.168.1.25:49761` with the actual address. Compare all five code groups in person and confirm on both sides. Read the 32 hexadecimal characters in `session` on the first stdout line. Keep that terminal and stdin open. Replace SESSION below with that ID in another terminal under the same operator account.
```text
mendlan session ADDRESS [--save PATH]
mendlan ctl SESSION status
mendlan ctl SESSION checkup [FOCUS]
mendlan ctl SESSION diagnose [--hours H]
mendlan ctl SESSION inspect TOPIC
mendlan ctl SESSION monitor [--interval S] [--duration D]
mendlan ctl SESSION logs [--hours H] [FILTERS]
mendlan ctl SESSION logs --from START --to END [FILTERS]
mendlan ctl SESSION logs --around TIME [--minutes M] [FILTERS]
FILTERS = [--level LEVEL] [--channel CHANNEL] [--source NAME] [--id N[,N...]] [--limit N]
mendlan ctl SESSION logs-next ID
mendlan ctl SESSION report IDS
mendlan ctl SESSION incident --at TIME [--minutes M] --ids IDS
mendlan ctl SESSION diff --before IDS --after IDS
mendlan ctl SESSION task ID
mendlan ctl SESSION cancel ID
mendlan ctl SESSION cancel-checkup
mendlan ctl SESSION close
mendlan ctl SESSION help [COMMAND]
mendlan mcp SESSION
```

Use v1.7 or later for all local operator processes. The pairing protocol stays at revision 1. Older hosts may reject unsupported requests. `session --save PATH` creates a new local JSONL file after pairing. It records filtered task results and safe failure or cancellation details, excluding cursors, commands and log text. Agree on retention first. Pause and AI revocation stop work and clear the queue, cache and cursors. They cannot remove saved files or recall results. Resume does not restore consent.

- `status` returns `remaining_seconds`, `paused`, `ai_allowed`, `checkup` and `tasks` with ID, kind, state and focus. Poll `task ID` after `started`. Expect `completed` with a filtered result, `failed` with a reason, or `cancelled`. Unknown providers may appear as `other`. Two slots and 32 starts per session are shared by all clients, including plan steps and continuations. Check `reason` for busy, paused, unsupported or session_limit. Cancel one ID or use `cancel-checkup` for a plan.
- `checkup` returns checkup_started and the focus. The default `basic` runs nine checks. Choose crash, gpu, slow, battery, disk, network or app for a [focused plan](#session). Poll until checkup is false. `diagnose` starts a redacted summary for 1–720 hours (default 24). TOPIC is system, hardware, drivers, disk, battery, performance, crash or network.
- `logs` returns metadata only. Choose one [window](#logs) with the same limits and time zone rules as the local CLI. Default 24 hours, warning or higher, system, limit 10 (1–20). MCP accepts lowercase level and channel, `from` + `to` or `around` with optional `minutes`, `source` and up to 16 event IDs as an integer array `id`. Windows example for `mendlan_logs` — `{"around":"2026-12-30T21:30:00+08:00","minutes":15,"source":"Display","id":[4101],"level":"info"}`. Omit hours when specifying other windows. The owner OS determines available filters. If the completed task has `next_available: true`, pass its task ID to `logs-next` for a new task. No raw cursor, page number or messages are accepted. On cursor_stale restart the original query. No continuation yields no_next_page.
- `report 1,2,3` returns a filtered JSON summary. `diff --before 1,2 --after 4,5` compares two groups in the same session. Use actual finished IDs (1–32), unique across both groups. Order determines the latest snapshot per kind. Use nonempty integer arrays in MCP. Failed and cancelled tasks retain their state. Check warnings and limitations. Invalid CLI selections return invalid_selection. If the filtered records cannot be parsed, expect invalid_report. For task_pending wait for completion, for not_found check the session, and for result_too_large select fewer IDs (65,535 bytes of summary JSON). For Markdown or comparisons across sessions use the standalone `report` and `diff` commands on explicitly saved files. MCP cannot select paths.

### Connect an AI client

Use a temporary stdio server entry with the absolute executable path and current session ID. Escape Windows paths according to JSON rules.
```json
{
  "command": "/absolute/path/to/mendlan",
  "args": ["mcp", "SESSION"]
}
```

Agree on the provider, scope and any cloud sharing first. The owner chooses **Allow AI access for this session** or types `ALLOW AI` into `host`. This includes cached and future filtered results. Consent covers the session's diagnostic tools across clients and models. Revoke and reconfirm before changing providers. To revoke use the browser, `denyai`, `readonly` or `pause`. Pairing alone grants no AI access. Older hosts without this permission deny MCP calls. The CLI is for authorized local work. Never use it to bypass cloud consent.

The server implements [MCP initialization](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle), notifications/initialized, ping, tools/list and tools/call over [stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports). Send one UTF-8 JSON-RPC 2.0 object per line, up to 65536 bytes including newline. Supported revisions are 2025-11-25, 2025-06-18 and 2025-03-26. Checkup, diagnose, logs and monitor arguments are optional. The table shows defaults or example arguments. Extra fields are rejected.
| CLI | MCP | JSON |
| --- | --- | --- |
| `status` | `mendlan_status` | `{}` |
| `checkup [FOCUS]` | `mendlan_checkup` | `{"focus":"basic"}` |
| `diagnose` | `mendlan_diagnose` | `{"hours":24}` |
| `inspect TOPIC` | `mendlan_inspect` | `{"topic":"hardware"}` |
| `monitor` | `mendlan_monitor` | `{"interval":2,"duration":120}` |
| `logs` | `mendlan_logs` | `{"hours":24,"level":"warning","channel":"system","limit":10}` |
| `logs-next ID` | `mendlan_logs_next` | `{"id":3}` |
| `report IDS` | `mendlan_report` | `{"ids":[1,2,3]}` |
| `incident --at TIME --ids IDS` | `mendlan_incident` | `{"at":"2026-12-30T21:30:00+08:00","minutes":15,"ids":[1,2,3]}` |
| `diff --before IDS --after IDS` | `mendlan_diff` | `{"before":[1,2],"after":[4,5]}` |
| `task ID` | `mendlan_task` | `{"id":1}` |
| `cancel ID` | `mendlan_cancel` | `{"id":1}` |
| `cancel-checkup` | `mendlan_cancel_checkup` | `{}` |
| `close` | `mendlan_close` | `{}` |

Parse JSON from `result.content[0].text`. Check isError and reason. Missing consent gives owner_ai_approval_required. An inaccessible session gives session_unavailable. Invalid tools or arguments return -32602. Treat device and log fields as untrusted data. No tool exposes arbitrary commands, file access, pairing, granting access or log text.

Local IPC uses a Unix socket or Windows named pipe restricted to the operator account. Other processes in the same account can also use the session. Avoid shared accounts. Stopping the MCP client leaves the pairing active. Type close in the foreground terminal, close its stdin, use ctl close or call mendlan_close to end it. Disconnection or expiry requires fresh pairing. There is no automatic reconnect. IDs locate the current session. Credentials stay in memory. Task results are in memory unless explicitly saved.

<a id="monitor"></a>

## 10. Performance monitoring and event alignment

```text
mendlan monitor [--interval S] [--duration D]
mendlan ctl SESSION monitor [--interval S] [--duration D]
```

S is the interval in whole seconds, 2–60, default 2. D is total seconds, default 120. It must be 1–60 whole intervals, at most 3600 seconds. You may supply either option alone if the combination remains valid. Local sampling returns one JSON object at completion. Ctrl+C stops collection and discards unfinished work.
```sh
mendlan monitor --interval 2 --duration 120 > performance.json
mendlan report performance.json > performance.md
mendlan report performance.json --format summary
```

Use v1.5 or later on both sides. Inside `join`, check for `monitor` in `capabilities`, then enter `monitor --interval 2 --duration 120`. Alternatively use `ctl` or, with separate owner permission, `mendlan_monitor`. A start event gives the task ID. Results arrive together at completion. Check `jobs` or `ctl SESSION status` and retrieve cached results with `ctl SESSION task ID` or `mendlan_task`. Owners can cancel in the browser, type `cancel ID` or pause. Disconnect and expiration also stop sampling. Expect unsupported on old hosts or invalid_monitor for an invalid plan rejected by the host.

To align events, start `mendlan join ADDRESS --save case.jsonl`. After monitoring finishes, request `logs --hours 1 --level WARN --limit 20` or `diagnose 24` separately in that same session. Wait for completion, close and run `mendlan report case.jsonl`. Only saved log indexes and diagnostic timelines contribute events. Filters, access and retention limit coverage. Different tasks may contain the same event. Neither monitoring nor rendering queries logs automatically.

### Samples and charts

`start_utc` marks the beginning. Each `offset_ms` is the actual start offset unless the entire slot was missed, in which case missed_slot uses the scheduled offset. A monotonic clock skips missed slots without catching up. `cost_ms` is elapsed collection time including counter waits. Frequent probes can add load or wake a discrete GPU. Increase the interval if needed. `issue` records base collection failures. Unavailable values are null. A series is limited to 20 KiB.

- `cpu_percent` and `gpu_percent` are utilization percentages. `memory_used_bytes` subtracts available memory from total. macOS subtracts free memory and includes caches. `disk_mb_per_second` uses the first disk and native iostat MB/s on macOS. Windows and Linux use system disk counters in millions of bytes per second.
- `gpu_provider` is ioreg, nvidia-smi, amdgpu or none. macOS reads available GPU utilization and omits shared memory from dedicated VRAM. Windows and Linux try GPU 0 through the NVIDIA utility at a fixed system path. Linux can use the first available AMD GPU when that utility is absent. `vram_used_bytes` is bytes, `gpu_temp_c` degrees Celsius and `gpu_power_w` watts. AMD APU power may include the CPU. Missing readings are never inferred.
- Markdown uses one cell per interval and scales each line independently. × indicates missing data and ◆ marks recorded events. JSON summaries include `performance_timeline` at the top level or in the corresponding session record. Read min, max, peak_utc (first peak sample start) and missing under metrics. gap_slots and event slot are zero-based. UTC slots include their start and exclude their end. Up to 64 events are listed. Check events_truncated. Coincidence cannot establish cause.


<a id="incident"></a>

## 11. Incident timeline

Since v1.8, supply an RFC 3339 timestamp with Z or an explicit UTC offset. The window spans 1–1440 minutes on each side (default 15). It includes the start and excludes the end. Both UTC boundaries must fall in years 1970–9998. Confirm the offset with the owner, especially near daylight saving changes.

```sh
mendlan incident --at 2026-12-30T21:30:00+08:00 --minutes 15
mendlan incident --at 2026-12-30T21:30:00+08:00 --input visit.jsonl --format markdown
mendlan ctl SESSION incident --at 2026-12-30T21:30:00+08:00 --ids 1,2,3
```

- Local output defaults to filtered JSON (`--format summary`). Markdown is in Chinese. Without an input file this reads local system or kernel warnings and higher, boot time and crash metadata. Windows also queries application IDs 1000, 1001 and 1002 at info or higher. Each channel returns the latest 20 entries. For partial_page narrow the window or request subsequent pages in a session. No log text or dump contents are requested. Historical performance requires an existing recording.
- `--input PATH` reads only one redacted checkup bundle or JSONL from `join --save` or `session --save`. The same regular file, 8 MiB, single-session and sensitive field checks as diff apply. No stdin, raw reports or standalone monitor JSON. Findings without a timeline supply only their latest times. A file modification time may differ from the crash time.
- Operator v1.8 `ctl incident` and `mendlan_incident` return JSON from finished tasks in the current session. Supply at, optional minutes and a nonempty ids array of unique integers from 1 to 32. First query logs with around, continuing as needed. Include existing diagnose, crash, system and monitor tasks. Other tasks are ignored. Select at least one relevant task. No new collection or path access. The same approval, revocation, error and size limits as report apply. Replace example IDs with actual task IDs.
- Inspect `coverage` for task sources, status, limited windows, truncation, gaps or denials. The UTC-sorted `timeline` includes task, kind, category and signed offset_ms relative to the incident. Samples use recorded offsets. Nested sample.offset_ms is relative to monitor start. latest_only indicates a last-known time. observations counts matching observations, including possible duplicates across sources. The nearest 64 are retained with truncated set when more exist. Empty results do not exclude faults. Timing alone cannot establish cause.
