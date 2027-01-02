# MendLAN v1.11.0 命令行与会话 API

[中文指南](README.zh-CN.md) | [English API](API.md)

本文覆盖公开的程序入口、交互输入和 JSON 输出。本机网页的 HTTP 接口仅供机主界面内部使用。首次连接请看[快速上手](README.zh-CN.md)。

[语法](#syntax) / [配对](#pair) / [诊断](#read) / [日志](#logs) / [会话](#session) / [审批](#approve) / [文件](#files) / [结果](#results) / [MCP](#mcp) / [Monitor](#monitor) / [故障时间线](#incident)

<a id="syntax"></a>

## 1. 调用语法

macOS / Linux 用 `./mendlan`，PowerShell 用 `.\mendlan.exe`。示例假定 `mendlan` 在 PATH 中。大写参数替换成实际值，方括号表示可选，竖线表示择一，输入时省略这些符号。提示中的 `YES`、`RUN` 等确认词按原样输入，区分大小写。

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

无参数进入 `gui`。短帮助和长帮助均显示用法，COMMAND 可替换为 `logs` 等顶层命令。版本命令显示程序版本。`info` 输出本机系统和 Rust 架构，用空格分隔，例如 `macos aarch64`，对应发布包中的 `arm64`。

ADDRESS 是数字 IP 和端口，例如 `192.168.1.25:49761` 或 `[fd00::25]:49761`。监听时指定本机某个地址，不接受通配地址。监听端口填 0 可自动分配，对端连接时使用实际显示的端口。`127.0.0.1` 仅供本机测试。路径含空格时加引号。所有路径都属于接收该参数的本机。

<a id="pair"></a>

## 2. 配对与发现

```text
mendlan gui [--no-open]
mendlan host ADDRESS [--minutes N] [--announce]
mendlan join ADDRESS [--save PATH]
mendlan discover [--interface IPV4] [--seconds N] [--sessions]
```

| 指令 | 行为 |
| --- | --- |
| `gui` | 机主使用。默认浏览器打开 127.0.0.1 私密链接。`--no-open` 仅打印链接。不要分享链接，保持终端开启。选择网卡和时长，可选开启发现，点击开始等待。首次打开限 120 秒。刷新、关页或心跳丢失约 15 秒将结束控制。 |
| `host` | 机主使用。接受一次持续会话。`--minutes` 范围 1–120，默认 30 分钟，配对后计时。`--announce` 在等待时公告，默认手动告知地址。 |
| `join` | 主控使用。标准输入接收指令，标准输出为 JSON Lines。`--save` 在验证初始状态后新建本地 JSONL 文件，已有文件会被拒绝。见[结果](#results)。 |
| `discover` | 主控被动收听。默认查找 `serve` 公告，`--sessions` 查找 `host` 和网页持续会话。`--interface` 是主控本机 IPv4，默认 `0.0.0.0`。`--seconds` 范围 1–15，默认 3 秒。输出候选地址 JSON 数组。 |

先启动机主端。连接后当面核对全部五组字符。每个终端用户在 60 秒内输入 `YES`，网页机主点击「五组一致，允许诊断」。不匹配或对端身份不明就拒绝。单次操作每次重新配对。公告使用 IPv4 UDP 49760，连接后停止。公告不能证明身份。空列表可能由过滤或热点隔离导致，可手动连接，IPv6 也用手动方式。

```sh
mendlan host 192.168.1.25:49761 --minutes 20 --announce
```

在主控电脑上先核实候选地址再连接。

```sh
mendlan discover --sessions --interface 192.168.1.30 --seconds 5
mendlan join 192.168.1.25:49761 --save case.jsonl
```

<a id="read"></a>

## 3. 诊断报告和专项查询

```text
mendlan diagnose [--hours H] [--format summary|markdown]
mendlan serve ADDRESS [--announce]
mendlan connect ADDRESS [--hours H] [--format summary|markdown]
mendlan report INPUT [--format summary|markdown]
mendlan diff BEFORE AFTER [--format summary|markdown]
mendlan incident --at TIME [--minutes M] [--input PATH] [--format summary|markdown]
mendlan inspect TOPIC
```

- `diagnose` 在本机采集。`serve` 等待单次诊断请求，`--announce` 允许普通 `discover` 发现。主控运行 `connect`。机主可在采集中按回车撤销。网络传输的单次报告上限为 4 MiB。H 范围 1–720 小时，默认 24。
- `diagnose` 和 `connect` 默认输出包含事件正文的**原始 JSON**。`connect` 即使指定了格式，也会把原始数据传给主控后再转换。若只允许传摘要，请使用持续会话中的 `diagnose`。
- `--format summary` 输出过滤后的 JSON，`--format markdown` 输出中文 Markdown 报告。`report` 转换一份不超过 8 MiB 的原始报告，默认 Markdown。INPUT 可为本地路径或代表标准输入的 `-`。也可输入一份 monitor JSON、一个离线体检包或一份 `join --save` 会话 JSONL。摘要和 Markdown 不能作为输入。
- `inspect` 返回含 `topic`、`platform`、`collected_utc` 和专项字段的 JSON 对象。单项限时 25 秒，最大 20 KiB。检查 `issue`、`issues`、缺失值和 null。本地失败时返回 `topic`、`error` 并以非零码退出。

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

每份 JSONL 只处理一个会话，最多 32 条，每行最多 65535 字节，末行也须换行。拒绝重复任务号、混合会话、平台冲突、损坏或敏感记录。旧文件无法核实同平台来源，使用前请确认来自同一设备。结构化结果含 `platform`、`legacy_unverified` 和按文件顺序排列的 `records`。每项给出任务号、类型、所属检查、状态、记录时间、筛选后的 `data` 和重新计算的 `guidance`。未知来源和限制会归并显示。旧文件不会补造未保存的失败任务和时间。保存时间不代表故障时间。

- 从 v1.6 起，`diff` 用于对比两份通过严格校验的离线体检包（`bundle_version: 1`）或 `join --save`、`session --save` 生成的会话 JSONL。`BEFORE` 与 `AFTER` 必须为单文件上限 8 MiB 的本地普通文件（不支持 `-` 与符号链接）；原始未脱敏报告、摘要 JSON、独立 `monitor` JSON 及非法或敏感输入均会被拒绝。默认输出中文 Markdown 报告（`# MendLAN 对比报告`）；`--format summary` 输出结构稳定的对比 JSON（含 `platform`、`legacy_unverified`、`before`/`after` 元数据、`warnings`、`limitations`、`guidance`、`topics`）。
- 平台与来源校验：两侧均有明确平台且不一致（如 `windows` vs `linux`）时直接拒绝对比；任一侧缺少 `session`（旧版记录）时设置 `legacy_unverified: true`，并在报告中明确提示“无法核实是否来自同一设备”；两侧具有相同非空 `session` 时在 `warnings` 中记录 `"same_session"`；单侧缺少平台时记录 `"platform_unverified"`。
- 快照选取与缺失边界：除日志外，同一文件内同一 `kind` 出现多条 `completed` 记录时，确定性选取最后一条 `completed` 记录，保留 `before_id`/`after_id` 并注明 `"multiple_snapshots_used_latest"`（若之后仍有失败或取消尝试则记 `"later_attempt_failed"`）。仅单侧存在、失败、取消、截断或带 `issues` 的项在状态、备注与限制中如实体现，绝不将缺失或失败推断为“已恢复”。
- 严禁跨快照按临时 ID（`disk_id`、`partition_id`、`volume_id`、`battery_id`）或数组下标配对：`disk` 仅当两侧各自唯一存在一个系统卷（唯一 `system: true` 卷，或 Unix `system_volume_bytes` + `free_bytes`）时计算系统卷可用空间差值，否则记录 `"disk_volumes_unpaired"`；`battery` 仅当两侧各自只有唯一一块电池、容量单位一致（`mwh`/`uwh`/`mah`/`uah`）且无 `battery_links_partial` 时计算满充容量、健康占比与循环次数差值，否则记录 `"battery_unpaired"`。
- 对比前请确认两份记录来自同一设备。只有两次设备采集时间均可用、启动时间顺序合理且第二次启动晚于首次采集超过一秒时，`reboot_likely` 才为 `true`。请结合事件记录确认。版本字段只保留可识别的版本格式。
- SMART 读数不可用、驱动问题明细不全或诊断事件采集受限时，相应的未知计数和差值为 `null`。完整采集且未发现问题时计数为 `0`。
- 从 v1.6.1 起，读取磁盘健康分组或卷数前应检查是否为 `null`。卷剩余空间缺测时不统计低空间卷数。健康信息不可用不影响已知的卷空间读数。
- `diagnose_scope_mismatch` 表示诊断来源或时间窗口长度不同，或无法核实。保留已知事件数与各类事件计数，差值为 `null`，相关建议归入 `not_comparable`。仅驱动列表受限、显卡信息缺失或时间线截断不影响事件总数。
- `monitor_plan_mismatch` 表示采样间隔或时长不同。保留峰值和缺失次数，不计算这两项的差值。建议采用相同的采样设置并复现相同负载。
- 日志按通道、来源、事件 ID 集合、等级、窗口时长、页码和每页上限分组，分别取最后一条已完成记录。范围不匹配、来源已脱敏为 `other`、翻页或截断时标记 `logs_not_comparable`。
- `guidance` 分为 `new`、`persisting`、`not_observed_in_after` 和数据不足时的 `not_comparable`（修后采样未再触发不单独证明根因已消除，且会单独标注非 `completed` 的 `before_status`/`after_status`）。`topics` 固定覆盖 10 大主题：`system`（含 `boot_utc` 变化及过滤后的版本字段）、`hardware`、`drivers`、`disk`、`battery`、`performance`（标注 `single_snapshot_only` 单次快照仅供参考）、`crash`、`network`、`diagnose`（按 `(source, id)` 对比 `findings` 与 `latest_utc`）和 `monitor`（对比 7 项指标峰值 `high` 与 `missing` 缺失数、`gap_slot_count`、`events_truncated` 与 `sample_issues`）。

单次远程报告在机主端先执行第一行，再在主控端执行第二行。

```sh
mendlan serve 192.168.1.25:49761 --announce
mendlan connect 192.168.1.25:49761 --hours 24 --format summary
```

| TOPIC | 数据边界 |
| --- | --- |
| `system` | 构建版本、启动时间。Windows / Linux 尝试读取固件版本。 |
| `hardware` | 过滤后的 CPU、GPU、内存。Windows 另取可用的显卡驱动、主板和内存条信息。 |
| `drivers` | Windows 设备问题代码最多 24 项，重点驱动最多 48 项。Unix 返回已加载模块统计及最多 48 条版本。 |
| `disk` | 容量与可用空间。Windows 设备关联见下文。Mac 查询系统卷 SMART，Linux 尝试读取 NVMe 计数。 |
| `battery` | 可用的电量、循环次数、设计及满充容量。仅比较同一电池且单位一致的数据。 |
| `performance` | CPU、内存和磁盘快照。Mac 磁盘采样使用首盘。 |
| `crash` | Windows 检查最近 720 小时最多 16 条 WER 错误检查和转储概况。存在第 17 条时设置 `bugchecks_truncated` 并记录 `bugchecks_limit`。已截断或旧记录恰有 16 条且无标志时，`diff` 标记 `bugchecks_incomplete`，总数和差值为 `null`。Mac 统计 .panic 文件，Linux 统计 .crash 文件。不读取转储内容。 |
| `network` | 统计接口和地址数量，分别检查 IPv4 和 IPv6 的网关与 DNS 配置。不返回地址，不发起外部探测。 |

Windows 主机通过 `device_links` 声明关联能力。仅在同一次 `inspect disk` 中，按 `volumes[].partition_ids` 查找 `partitions[].partition_id`，再用 `disk_id` 关联 `physical_disks` 和含该编号的 `disks` 健康记录。跨盘卷可有多个分区。仅在物理盘上有对应字段时才可归属 SMART 预测。`inspect battery` 的 `batteries[]` 按 `battery_id` 分组，可能含 `charge_percent`、`design_mwh`、`full_mwh`、`cycles`。编号不能跨快照使用。检查 `disk_links_partial`、`disk_links_unavailable`、`disk_topology_changed`、`battery_links_partial`。缺失值表示未知。旧数组仍独立，切勿按下标关联。

### v1.11 网络配置

本机运行 `mendlan inspect network`。会话内使用 `inspect network`，或用 `checkup network` 加查驱动。MCP 调用 `mendlan_inspect` 时传入 `{"topic":"network"}`。

- `interface_count` 按系统枚举的接口名去重，包含回环接口。`ipv4_count` 和 `ipv6_count` 统计地址条目，排除回环、未指定、多播和 IPv4 受限广播地址。`private_ipv4_count`、`link_local_ipv4_count`、`link_local_ipv6_count` 是其中的子集。可能包含虚拟网卡。结果不含接口名、IP 或 MAC 地址。
- `ipv4_gateway_configured` 和 `ipv6_gateway_configured` 分别检查 Windows 网卡的网关设置或 Unix 默认路由。旧字段 `gateway_configured` 在 Windows 覆盖两种地址族，在 Unix 仅覆盖 IPv4。优先使用分项标志。Linux 以 /proc 中可见的路由表为准。
- `ipv4_dns_configured` 和 `ipv6_dns_configured` 表示解析器地址所属的协议族。`dns_configured` 汇总两者。本地 DNS 代理也计入配置，不能据此确定解析是否成功或支持哪些记录类型。
- 检查 `issues` 中的 `gateway_unavailable`、`ipv6_gateway_unavailable` 和 `dns_unavailable`。缺失表示未知。`diff` 在两侧均有数据时比较计数和配置标志。报告会提示未发现主机地址或只有链路本地地址的情况。不会发起外部流量验证连通性。

### v1.10 崩溃分析

本机运行 `mendlan inspect crash`，会话中可用 `checkup crash`。用 `incident` 对照症状出现时间。

- Windows 的 `bugchecks[]` 保留数字 `code`。常见码附带[微软停止码名称](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-code-reference2) `stop_name`，例如 278（0x116）对应 VIDEO_TDR_FAILURE。未映射时省略名称。非零无符号 32 位码的 `observed_count` 表示同一快照内该码出现的次数，包含时间线窗口外的记录。不要逐行相加。导入报告时重新计算名称和次数。
- `crash_files[]` 保留最近 16 个可用的文件修改时间 `time_utc`，`file_type` 为 `minidump`、`panic` 或 `crash`。Windows 可额外记录一个 MEMORY.DMP，类型为 `memory_dump`。文件统计不受 720 小时限制。`crash_files_limit` 表示有更多文件，`dump_metadata_unavailable` 表示元数据不完整。结果不含路径或文件正文。
- 在 `incident` 中区分 `crash_file` 修改时间与 `bugcheck` 事件。同一次故障可能产生多条观测，不能仅凭停止码名称判定故障部件。

### v1.9 硬件健康读数

沿用 `mendlan inspect TOPIC`、配对会话、`ctl SESSION inspect TOPIC`、`mendlan_inspect` 和体检包。使用新版本主机采集，主控也应升级以保留字段。传感器视驱动、权限和设备而定。缺失或 null 表示未知，明确的 0 是读数。以下扩展不改变配对协议。不要根据单次快照判定故障或降频。

| 主题 | 字段与限制 |
| --- | --- |
| system | Windows 和 Linux 可报告固件日期 `firmware_date`（YYYY-MM-DD）与 `uefi`。Linux 仅在可确认 EFI 时返回 true。这不表示安全启动已启用。 |
| hardware | `physical_cores`、`logical_processors`。Windows 额外提供系统内存槽位 `memory_slots`、已装模块数 `memory_modules_installed`，以及最多 16 条 `memory_modules`，含 bytes、配置速度 speed（WMI 报告值）、smbios_type 和 form_factor 数字代码。固件计数可能包含板载内存。Windows 和 Linux NVIDIA 可用时提供 `gpu_driver_versions`，不得按数组位置与型号匹配。 |
| disk | 查看 `disks[]` 的 nvme 标记、temperature_c、power_on_hours、wear_percent（已用寿命，非剩余量）。Windows 尝试前 4 个物理存储对象的 read_errors_uncorrected 和 write_errors_uncorrected。Linux 可读内核温度，并在已安装且有权限时用固定路径 `/usr/sbin/smartctl -A -j` 查询 NVMe，包括 media_errors、unsafe_shutdowns 和 critical_warning 位掩码。控制器计数可能由多个命名空间共享。reliability_partial 表示部分读数缺失。传统 SMART 故障预测不可用不排除独立计数可读。macOS 保留系统卷 SMART 状态。 |
| battery | 同一电池、同一单位的满充容量除以设计容量得到 `health_percent`，不强制截为 100%。另有 voltage_mv、battery_power_mw（充电为正，放电为负，Mac 由电压和电流估算）、可用的 external_power。Windows 和 Linux 查看 batteries[]，Mac 查看顶层。不要混用多块电池或把电池功率当作整机功耗。 |
| performance | Windows 处理器总计或 Linux CPU0 的 cpu_frequency_mhz。Linux 可提供指定 CPU 驱动的最高 cpu_temp_c 和最多 16 个 fan_rpm，不能假定风扇位置。GPU 沿用 monitor 的 gpu_provider、gpu_percent、vram_used_bytes、gpu_temp_c、gpu_power_w。采集可能唤醒独显，Apple 通常仅有利用率。 |

磨损达到 100%、严重警告、介质或不可纠正错误会触发备份与复核建议。累计值不代表本次故障原因。MendLAN 不自动安装驱动、提权或写入设备。

### 离线体检包

无需配对或互联网。运行 `mendlan checkup` 预览本机体检数据，或在机主网页选择「仅做本机体检」。网页使用回环地址，与远程协助互斥。检查结束后展开「查看完整导出内容」，确认后点击「下载脱敏包」。取消或清除并返回可丢弃本次内存数据，已下载的副本需自行保管。

网页默认中文，右上角可切换英文，配色跟随系统。用 Tab 移动焦点，用 Enter 或空格操作按钮。网卡按连接状态、地址类型及名称启发式排序，仍可手动选择虚拟网卡。页面显示本机系统、架构、可用线程数、版本、当前任务、授权状态和最近五项机主操作。操作列表仅含时间和类别，会话结束后清除。

```text
mendlan checkup [--export PATH]
mendlan checkup --export "offline case.jsonl"
mendlan report "offline case.jsonl" --format summary
mendlan report "offline case.jsonl" > repair.md
```

本机命令顺序执行八项 `inspect` 和最近 24 小时的诊断摘要，专项体检可通过 `join`、`ctl` 或 MCP 发起。进度写入标准错误，标准输出为完整 JSONL 预览。默认不写文件。`--export PATH` 在本次采集时额外写出与预览相同的内容，父目录须已存在，不能覆盖或包含 `..` 路径分量。重新执行会重新采样。可直接将标准输出传给 `mendlan report -`。

单一 UTF-8 文件沿用 v1.2 记录结构，每行另含 `bundle_version: 1`。共九行，依次为 system、hardware、disk、battery、performance、drivers、crash、network、diagnose。任务号为 1–9，`focus` 为 basic。单项失败仍保留原因。整包沿用 8 MiB 和单行 65535 字节限制，须有末尾换行。拒绝未知版本、混合来源、缺行和顺序错误。导入不解压、不访问包内路径。包内不含日志正文、命令输出、设备序列号字段或转储文件。硬件型号和时间仍可能识别设备，转交前请复核。

<a id="logs"></a>

## 4. 日志查询

本机执行要加程序名，持续会话中直接以 `logs` 开头。三种时间条件只能选一种，省略时查询待修机最近 24 小时。

```text
mendlan logs [--hours H] [FILTERS]
mendlan logs --from START --to END [FILTERS]
mendlan logs --around TIME [--minutes M] [FILTERS]

mendlan logs --cursor TOKEN [--messages]
FILTERS = [--channel system|application] [--source NAME] [--id N[,N...]]
          [--level critical|error|warning|info|all] [--page P] [--limit L] [--messages]
```

| 参数 | 行为 |
| --- | --- |
| `--hours H` | 1–720。相对时间窗口只接受第 1 页。 |
| `--from START --to END` | 最长 30 天。纯日期按 UTC 自然日计算，含结束日。RFC 3339 时间戳必须带 Z 或偏移量，含起点、不含终点。起始年份最早 1970，终点年份最晚 9998。 |
| `--around TIME --minutes M` | 必须带时区，中心时间前后各取 1–1440 分钟，默认各 10 分钟。 |
| `--channel` | Windows 默认 `system`，也可选 `application`。Unix 仅支持 `system`。 |
| `--source` | 完整来源名称，匹配时忽略 ASCII 大小写。限 1–96 个 ASCII 字母、数字、空格或 `._-()`，首尾无空格。名称含空格时用双引号。Unix 仅接受 `kernel`。 |
| `--id` | 仅 Windows。最多 16 个 0–65535 的整数，逗号分隔，不加空格。匹配任一编号，同时满足其余筛选条件。 |
| `--level` | 指定最低严重程度，包含该级及以上。见下表。 |
| `--cursor TOKEN` | 只接受上页的 `next_cursor`，正文页必须再次加 `--messages`。不得附加时间、页码或其他筛选。 |
| `--limit L --page P` | L 范围 1–20，默认 10。P 从 1 开始。本页首条须在前 500 条内。例如每页 7 条时，第 72 页可返回最后 3 条。 |
| `--messages` | 包含敏感正文摘录。本机直接读取，远程需要为当前页单独授权。 |

等级不区分大小写，`WARN` 等同于 `warning`，查询结果使用规范小写值。数字越小越严重。

| `--level` | 返回等级 |
| --- | --- |
| `critical` | 严重（1） |
| `error` | 严重、错误（1–2） |
| `warning`（默认） | 严重、错误、警告（1–3） |
| `info` | 严重至信息（1–4） |
| `all` | 当前来源能提供的全部等级 |

Windows 在事件源按等级筛选。Linux 内核 journal 优先级 0–2、3、4、5–6、7 分别映射为 1、2、3、4、5。Mac 内核 Fault、Error、Default/Info、Debug 分别映射为 1、2、4、5。Mac 没有独立警告级，查询 WARN、INFO、ALL 会提示 `warning_level_unavailable`。调试记录仅在 ALL 下可见，受系统留存限制。两个 Unix 平台的编号均为 0。仅 `logs` 接受等级参数。`diagnose` 维持原有范围，Windows 保留重启前后上下文。

```sh
mendlan logs --hours 6 --level ERROR
mendlan logs --around 2026-12-20T15:32:00+08:00 --minutes 10 --level warning
mendlan logs --from 2026-12-20 --to 2026-12-22 --page 2 --limit 20
```

以下为 Windows 示例。事件来源需在待修机上存在。

```text
logs --channel application --source "Application Error" --id 1000,1001 --level info
logs --source nvlddmkm --hours 72
logs --from 2026-12-20T00:00:00+08:00 --to 2026-12-21T00:00:00+08:00 --id 41,6008
logs --around 2026-12-20T15:32:00+08:00 --minutes 2 --limit 1 --messages
```

返回的 `query` 给出解析后的 UTC 时间窗。`events` 从新到旧，每行含 `time`、`source`、`id`、`level`。正文请求还返回 `message` 和 `message_truncated`，每条约限 680 个 JSON 编码字节。整页上限 20 KiB。分别检查 `issues`、`truncated`、`has_more` 和 `next_page`。手动使用 `--page` 时改用上次 `query.from` 与 `query.to` 的精确时间，保持筛选和页大小不变。每页重新读取实时日志。遇到 `scan_limit`、`page_limit` 或 `events_partial` 时缩小窗口。空结果不能排除故障。

优先使用 `logs --cursor TOKEN`。将 TOKEN 换成上页非空的 `next_cursor`，正文页使用 `logs --cursor TOKEN --messages`，每页重新授权。续查固定已解析的时间窗、筛选、页大小和正文模式，重新核对已读索引及下一条记录。若返回 `cursor_stale`，本页为空，请从第一页重查。游标包含筛选条件，不包含正文或授权。仅在同一设备上使用，仍受 500 条上限约束。旧主机缺少 `log_cursor` 时使用固定窗口加页码。若缺少 `log_levels`，旧版 Unix 主机可能只返回警告及以上。

<a id="session"></a>

## 5. 持续会话输入

配对后逐行输入，**不带程序名**。保持标准输入打开。不要添加仅限外层 CLI 的选项。网页机主使用对应按钮。

| 输入方 | 指令 | 效果 |
| --- | --- | --- |
| 双方 | `status`、`jobs` | 查看剩余时间、权限、待审批请求和任务状态。已经完成的结果仅发送一次。 |
| 主控 | `checkup [FOCUS]` | 启动一组只读检查，见下表。 |
| 主控 | `cancel checkup` | 放弃排队项目并请求停止本组运行中的任务。 |
| 主控 | `capabilities` | 同样返回状态，检查 `protocol`、`version`、`inspect` 和 `logs`。 |
| 主控 | `diagnose`、`diagnose H` | 脱敏摘要，默认 24 小时，范围 1–720。这里不用 `--hours`，无原始输出选项。 |
| 主控 | `inspect TOPIC` 或 `TOPIC` | 支持[八项专项查询](#read)的任一名称，例如直接输入 `disk`。 |
| 主控 | `monitor [--interval S] [--duration D]` | [持续性能采样](#monitor)，完成后返回整组数据。 |
| 主控 | `logs [OPTIONS]` | 支持全部[日志参数](#logs)。含空格来源使用 `--source "Application Error"`。请在会话外查命令帮助。 |
| 双方 | `cancel ID` | 按数字任务号取消一个正在运行的任务。 |
| 机主 | `pause` | 取消所有任务、清除待审批请求并暂停受理。 |
| 机主 | `resume` | 恢复只读诊断，不恢复命令审批。 |
| 机主 | `review` | 未暂停时开启命令提案接收，每条仍须审批。 |
| 机主 | `readonly` | 撤销命令审批和待确认的正文请求，停止命令和正文任务，保留普通诊断。 |
| 双方 | `close` | 结束会话，再次连接须重新配对。 |

每次会话最多启动 32 项任务，同时运行 2 项。忙时拒绝请求，不会排队。主控静默或消息尚未收全时，机主依然能在本地暂停、撤权和取消。`cancelling` 表示正在停止，`cancelled` 表示任务已停止。任务失败时 `status.tasks` 可含简化原因 `reason`。到期、标准输入关闭或断连也会结束会话。文件传输独立配对。协议 1 按能力声明启用可选功能。v1 主控兼容未声明协议号且基本格式有效的旧版状态。显式声明未知协议号会断开。版本号不表示已获授权。

### 体检与专项

以下为 v1.2 及以上的 `join` 语法，v1.7 主控另支持 [ctl 和 MCP](#mcp)。每次运行一组，每项占用一个普通任务名额。保持会话打开，收到 `checkup_finished` 后再开始下一组。机主暂停会取消运行中的项目，恢复后继续尚未启动的项目。已取消项目不会自动重试。`cancel ID` 只停止单项。体检不提议命令、不传文件、不请求正文。

| 指令 | 查询顺序 |
| --- | --- |
| `checkup` | system, hardware, disk, battery, performance, drivers, crash, network, diagnose 24 |
| `checkup crash` | crash, diagnose 72, drivers |
| `checkup gpu` | hardware, drivers, diagnose 48 |
| `checkup slow` | performance, disk, hardware |
| `checkup battery` | battery, performance |
| `checkup disk` | disk, diagnose 72 |
| `checkup network` | network, drivers |
| `checkup app` | `logs --channel application --hours 24 --level info --id 1000,1001,1002 --limit 20`, crash, performance |

应用通道仅 Windows 支持，其余平台跳过该项并继续。旧主机缺失能力时检查受限提示。配置存在不能证明能访问外网。主控输出 `checkup_started`、`checkup_progress`、`checkup_finished`，含 `focus` 和 `total`。进度和结束事件中的 `finished` 包含已结束及跳过项，`limited` 包含受限、失败、取消或跳过的项，`cancelled` 表示已请求整组取消。完成项附任务号和 `guidance`，分列观测、假设、建议。筛查提示包括 CPU ≥90%、可用内存或卷空间 <10%、同一电池满充容量低于设计值的 80%。单次采样不能确认根因。

<a id="approve"></a>

## 6. 日志正文与命令审批

**单页正文。** 机主核对解析后的窗口、通道、筛选、页码、条数和任务号，60 秒内输入 `SHARE ID` 或 `denylogs ID`，也可使用网页按钮。授权只覆盖当前页，不需要先开启命令审批。下一页再次申请，拒绝、取消或超时后不能复用。

**持续会话命令。** 机主先输入 `review`。主控用 `exec LINE` 提案，例如 `exec echo ready`。这里余下的整行就是要执行的 Shell 命令，不用把整行包在一对引号里。

| 阶段 | 普通账户 | 已提权账户 |
| --- | --- | --- |
| 机主批准具体提案 | `RUN TICKET` | `RUN ADMIN TICKET` |
| 机主拒绝或在执行前撤回 | `deny TICKET` | `deny TICKET` |
| 主控复核返回的提案并确认 | `RUN TICKET` | `RUN ADMIN TICKET` |

每次核对目标 Shell、账户权限和完整命令。一次只接受一条待审批提案，每一步限 60 秒。使用实际提案号，例如 `RUN 3`。启动后按任务号取消。命令结果将两路输出各保留前 2048 字节并转成文本，返回 `exit_code`、`stdout`、`stderr` 和 `truncated`。

**单次命令。** 机主执行第一条，主控执行第二条。LINE 作为一个 Shell 参数传入。

```text
mendlan maintain ADDRESS [--timeout SECONDS] [--require-admin]
mendlan exec ADDRESS LINE
```

```sh
mendlan maintain 192.168.1.25:49761 --timeout 60
mendlan exec 192.168.1.25:49761 'echo ready'
```

`--timeout` 范围 1–86400 秒，默认 3600。`--require-admin` 要求程序启动时已具管理员或 root 权限，否则拒绝监听。配对后机主、主控依次在各自 60 秒内输入 `RUN` 或 `RUN ADMIN`，**不加提案号**。其他回答视为拒绝。运行中按回车可取消。主控实时接收标准输出和错误输出，直接显示到终端时会过滤控制字节。程序返回远端 Shell 报告的退出码。

两种模式均以机主程序的现有权限非交互执行，Windows 用 Windows PowerShell，Unix 用 `/bin/sh`。LINE 仅允许可打印 ASCII 和 U+4E00–U+9FFF 基本汉字，最多 1024 个 UTF-8 字节，不允许空白命令。输出未经脱敏。单行也能执行多项修改。不要填写凭据或直接照搬日志里的指令。取消不能回滚修改或收回已发出的数据。

<a id="files"></a>

## 7. 单文件传输

```text
mendlan accept ADDRESS DESTINATION
mendlan upload ADDRESS SOURCE

mendlan offer ADDRESS SOURCE
mendlan download ADDRESS DESTINATION
```

每组使用一次新连接，先执行机主端命令。两端可选择不同的本地路径。

| Direction / 方向 | Owner / 机主 | Operator / 主控 |
| --- | --- | --- |
| Upload / 上传 | `mendlan accept 192.168.1.25:49761 input.zip` | `mendlan upload 192.168.1.25:49761 "test file.zip"` |
| Download / 下载 | `mendlan offer 192.168.1.25:49761 sample.zip` | `mendlan download 192.168.1.25:49761 copy.zip` |

单个普通文件最大 1 GiB。选择可信目标目录。已有普通文件需接收方在配对前输入 `OVERWRITE`。不接受目录或最终路径为符号链接的文件。双方核对配对码，传输时可按回车取消。接收方验证大小及 SHA-256 后提交临时文件。若回执丢失，重试前先核实目标文件。文件不会自动运行，敏感文件另行授权。

<a id="results"></a>

## 8. 输出与失败处理

交互提示与运行提示写入标准错误。顶层成功通常退出 0，CLI 参数语法错误退出 2，其他失败为非零。单次 `exec` 可返回远端进程的非零码。`join` 中按行解析标准输出的 JSON Lines。无效输入有时只在标准错误中提示。未收到 `started` 时不要假定已创建任务。

| 事件 | 含义 |
| --- | --- |
| `status` | 包含 `protocol`、`version`、`paused`、`remaining_seconds`、`inspect`、`logs`、`tasks`、`review`、`log_request`。检查 `review.pending.waiting_for` 的值是 `owner` 还是 `operator`。 |
| `proposed` | 命令提案已编号，尚未启动。 |
| `started`、`cancelling` | 用 `id` 跟踪任务，`kind` 标记查询类别或命令。 |
| `completed` | 读取 `result`。命令完成后仍可能有非零退出码。 |
| `failed`、`cancelled` | 无可用结果，检查可能存在的 `reason`。 |
| `rejected` | 常见原因包括 `paused`、`read_only`、`busy`、`session_limit`、`unsupported`、`invalid_log_query`、`pending_review`、`pending_log_review`、`not_approved`、`not_running` 和 `invalid_request`。 |
| `closed` | 会话正常结束。异常断开时可能没有此事件。 |

以下为省略部分字段的示例。其他任务的结果可能穿插返回。

```jsonl
{"event":"started","kind":"disk","id":2}
{"event":"completed","kind":"disk","id":2,"result":{"topic":"disk","issues":["smart_unavailable"]}}
{"event":"rejected","reason":"read_only"}
```

- 采集失败原因包括 `component_missing`、`access_denied`、`timeout`、`unsupported`、`invalid_data`、`result_too_large`、`cancelled`、`collection_failed`。先核对现有证据，再决定是否需要更多权限。
- v1.0.1 的原始报告、摘要和日志页增加 `coverage`。查看 `source`（system、application、kernel 或 unknown）、`from`、`to`、`count`（本次返回的事件数，并非匹配总数）、`truncated` 和 `issues`。报告另含 `driver_count`。没有截断标记不能证明有读取权限或日志完整留存。日志页顶层 `truncated` 也涵盖其他限制，单条正文截断看 `message_truncated`。
- `events_limit`、`drivers_limit`、`restart_candidates_limit`、`before_limit`、`after_limit` 分别标明常规事件超过 100 条、驱动超过 512 项、Windows 重启候选超过 64 条、重启前后分别超过 50 条。Windows 先筛选来源和事件编号。摘要的 `timeline_truncated` 仅标记时间线展示超过 64 条。协议 1 的传输格式保持不变。旧版 `report` 可能拒绝含 `coverage` 的新原始 JSON，请使用新版。旧文件未记录的截断无法补推。
- 原始报告包含 `start`、`end`、`system`、`drivers`、`events`、`issues` 及推导的 `restart_evidence`。摘要包含 `platform`、`start_utc`、`end_utc`、`hardware`、`driver_count`、`event_count`、`findings`、`timeline`、`issues`。`event_index` 是同一份原始报告中的零基事件下标。时间线仅保留最近 64 条已识别记录。
- `--save` 对诊断摘要、性能序列、专项和索引保存 `id`、`kind`、`result`、`event`、随机会话号 `session` 和主控保存时间 `recorded_utc`，体检项目另有 `focus`。已启动后失败或取消的只读任务仅记录状态与受限原因，结果为 null。跳过命令、正文页、未启动的请求和检测到的敏感内容。写盘错误可能导致停止保存，但会话继续，注意标准错误提示。直接记录标准输出会包含更多敏感数据。过滤结果仍可能识别设备，向云服务分享前需要另行授权。

<a id="mcp"></a>

## 9. 前台主控会话和 MCP

待修机启动 `gui` 或 `host`。主控运行 `mendlan session 192.168.1.25:49761`，地址换成机主提供的值。按普通流程人工核对五组配对码，双方确认。标准输出第一行的 `session` 是 32 个十六进制字符的本地会话号。保持此终端和标准输入打开。下列命令中的 SESSION 由同一主控账户在另一个终端替换为该编号。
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

主控端的本地进程请统一使用 v1.7 或更新版本，配对协议仍为 1。旧主机可能拒绝不支持的操作。`session --save PATH` 在配对后新建本地 JSONL 文件，保存过滤后的任务结果、失败或取消状态，排除游标、命令和日志正文。请先约定留存范围。暂停或撤销 AI 授权会停止任务，清除队列、缓存及游标。已经保存的文件和已交付的数据无法撤回，恢复后不会自动重新授权。

- `status` 返回 `remaining_seconds`、`paused`、`ai_allowed`、`checkup` 和 `tasks`，包含任务编号、类型、状态和专项名称。收到 `started` 后以 `task ID` 查询。完成时返回 `completed` 和过滤后的结果，失败时为 `failed` 和原因，取消时为 `cancelled`。未知来源可能显示为 `other`。每次会话最多并发两项、启动 32 项，所有客户端、体检步骤和翻页共享额度。遭拒时查看 `reason`，如 busy、paused、unsupported 或 session_limit。可取消单项或用 `cancel-checkup` 停止整组。
- `checkup` 返回 checkup_started 和 focus，默认 `basic` 执行九项。可选 crash、gpu、slow、battery、disk、network 或 app，详见[专项体检](#session)。轮询至 checkup 为 false。`diagnose` 独立启动脱敏诊断，范围 1–720 小时，默认 24 小时。TOPIC 为 system、hardware、drivers、disk、battery、performance、crash 或 network。
- `logs` 只返回索引。选择一个[时间窗口](#logs)，范围、时区与本机 CLI 相同。默认最近 24 小时、warning 及以上、system 通道，每页 10 条（1–20）。MCP 使用小写 level 和 channel，可传 `from` 与 `to`，或 `around` 和可选的 `minutes`，支持 `source` 及最多 16 个事件编号组成的整数数组 `id`。Windows 的 `mendlan_logs` 示例为 `{"around":"2026-12-30T21:30:00+08:00","minutes":15,"source":"Display","id":[4101],"level":"info"}`。指定其他窗口时省略 hours。筛选条件由待修机系统决定。完成后若任务有 `next_available: true`，将该任务号传给 `logs-next` 启动下一页任务。不接受原始游标、页码或正文参数。遇到 cursor_stale 重新查询，无后续页返回 no_next_page。
- `report 1,2,3` 返回过滤后的 JSON 摘要。`diff --before 1,2 --after 4,5` 对比同一会话的两组任务。请替换为实际已结束的任务编号（1–32），组内和跨组均不得重复。传入顺序决定同类快照的先后，MCP 使用非空整数数组。失败及已取消任务保留状态。核对 warnings 和 limitations。CLI 编号选择无效返回 invalid_selection，记录解析失败返回 invalid_report。遇到 task_pending 等待完成，not_found 检查会话，result_too_large 减少编号（摘要 JSON 上限 65535 字节）。生成 Markdown 或跨会话对比时，使用独立的 `report` 和 `diff` 命令读取显式保存的文件。MCP 无法指定路径。

### 接入 AI 客户端

把可执行文件绝对路径和会话号填入客户端的临时 stdio 服务器配置。Windows 路径使用 JSON 转义。
```json
{
  "command": "/absolute/path/to/mendlan",
  "args": ["mcp", "SESSION"]
}
```

双方先约定服务商、范围以及是否允许上传云端。机主在网页点击「仅本次允许 AI 访问」或在 `host` 输入 `ALLOW AI`，授权本会话已缓存及后续的过滤结果。每次授权覆盖整个会话内可用的只读工具，不绑定单一模型。更换服务商前须撤权并重新确认。机主可在网页撤销，或输入 `denyai`、`readonly` 或 `pause`。普通配对不包含 AI 授权。旧主机不提供 AI 授权时，MCP 请求被拒绝。CLI 用于机主已批准的本地人工诊断，不得借 CLI 绕过云端授权。

支持 [MCP 初始化](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、notifications/initialized、ping、tools/list 和 tools/call。使用 [stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) 逐行收发 UTF-8 JSON-RPC 2.0，每个输入行含换行最多 65536 字节。支持协议日期 2025-11-25、2025-06-18 和 2025-03-26。checkup、diagnose、logs 和 monitor 的参数均可省略。表中展示默认值或调用示例，拒绝额外字段。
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

从 `result.content[0].text` 解析 JSON。检查 isError 与 reason，未授权时为 owner_ai_approval_required，无法访问会话时为 session_unavailable。工具名称或参数错误返回 -32602。所有设备和日志字段均视为不可信数据。工具无通用命令、文件读写、配对、授权和日志正文入口。

主控使用受本机账户限制的 Unix 套接字或 Windows 命名管道。同一账户的其他本地进程也可能使用会话，勿使用共享账户。MCP 客户端退出不终止配对。主控终端输入 close、关闭标准输入、执行 ctl close 或调用 mendlan_close 会结束配对。失联或超时后需重新配对，无自动重连。会话号只定位当前进程，凭据只存在内存中，任务结果默认不落盘。

<a id="monitor"></a>

## 10. 性能监控与事件对齐

```text
mendlan monitor [--interval S] [--duration D]
mendlan ctl SESSION monitor [--interval S] [--duration D]
```

S 是采样间隔，整数 2–60 秒，默认 2。D 是总时长，默认 120 秒，必须为 S 的 1–60 倍，最长 3600 秒。两个参数均可单独传入，组合仍须符合上限。本机结束时输出单个 JSON 对象，Ctrl+C 停止并丢弃未完成的序列。
```sh
mendlan monitor --interval 2 --duration 120 > performance.json
mendlan report performance.json > performance.md
mendlan report performance.json --format summary
```

两端使用 v1.5 或更新版本。在 `join` 确认 `capabilities` 中 `monitor` 为 true 后，输入 `monitor --interval 2 --duration 120`。也可使用 `ctl`，或由机主单独授权后调用 `mendlan_monitor`。启动响应含任务号，完成后一次性返回样本。用 `jobs` 或 `ctl SESSION status` 查看任务，使用 `ctl SESSION task ID` 或 `mendlan_task` 读取缓存。机主可用网页取消、`cancel ID` 或 `pause` 停止。断连和会话到期也会停止。旧主机返回 unsupported，服务端拒绝非法组合时返回 invalid_monitor。

要与事件对照，用 `mendlan join ADDRESS --save case.jsonl`。监控结束后在同一会话另行执行 `logs --hours 1 --level WARN --limit 20` 或 `diagnose 24`。等任务完成后退出，在终端运行 `mendlan report case.jsonl`。事件只来自已保存的索引和摘要时间线，可能受筛选、权限和留存限制。同一事件在不同任务中可能重复出现。监控和报告均不自动查询日志。

### 样本与趋势图

`start_utc` 是采样起点。每个样本的 `offset_ms` 为相对起点的实际启动时间，错过整个时段时标记 missed_slot 并使用计划偏移。按单调时钟调度，跳过空档，不追补。`cost_ms` 为该轮采集耗时，包含系统计数器等待，不等同于 CPU 用时。频繁启动系统工具可能增加负载或唤醒独显，必要时增大间隔。`issue` 记录本轮基础采集错误，缺少的单项指标为 null。单次结果最多 20 KiB。

- `cpu_percent` 和 `gpu_percent` 为利用率百分比。`memory_used_bytes` 是总量减可用量，macOS 减空闲量，包含缓存。首盘以外的吞吐不计入 macOS 的 `disk_mb_per_second`，沿用 iostat 的 MB/s。Windows 和 Linux 使用系统磁盘计数器，按每秒一百万字节计。
- `gpu_provider` 为 ioreg、nvidia-smi、amdgpu 或 none。macOS 读取可用的 GPU 利用率，不把共享内存当作独立显存。Windows 和 Linux 优先使用固定系统路径的 NVIDIA 工具读取 0 号 GPU。Linux 无此工具时尝试首个可用的 AMD GPU。`vram_used_bytes` 单位为字节，`gpu_temp_c` 为摄氏度，`gpu_power_w` 为瓦。AMD 集成显卡功耗可能包含 CPU。传感器不支持或不可读时不推测。
- Markdown 每格为一个间隔，每行独立缩放，× 表示缺测，◆ 表示该格有已记录事件。JSON 摘要的 `performance_timeline` 在本地报告顶层或会话监控记录中。查看 metrics 的 min、max、peak_utc 和 missing。峰值时间为首次达到最高读数的采样起点。gap_slots 和事件 slot 从 0 开始，按 UTC 左闭右开区间归属。events 最多列出 64 条，溢出看 events_truncated。时间重合不能证明因果关系。


<a id="incident"></a>

## 11. 故障时间线

从 v1.8 起，指定带时区的 RFC 3339 时间。窗口为目标时刻前后各 1–1440 分钟，默认各 15 分钟。起点包含、终点不含，边界年份限 1970–9998。先向机主确认时区，尤其是夏令时切换附近。

```sh
mendlan incident --at 2026-12-30T21:30:00+08:00 --minutes 15
mendlan incident --at 2026-12-30T21:30:00+08:00 --input visit.jsonl --format markdown
mendlan ctl SESSION incident --at 2026-12-30T21:30:00+08:00 --ids 1,2,3
```

- 本机默认输出过滤后的 JSON（`--format summary`），可选中文 Markdown。无输入文件时，读取本机系统或内核 warning 及以上索引、启动时间和崩溃元数据。Windows 另查 application 通道 info 及以上的 1000、1001、1002 事件。每个通道只取最新 20 条，遇到 partial_page 缩小窗口或通过会话续查。不会读取日志正文或转储内容，也不能补采历史性能数据。
- `--input PATH` 只读取一个脱敏体检包或 `join --save`、`session --save` 的 JSONL 文件。沿用 diff 的普通文件、8 MiB、单会话和敏感字段校验，不接受标准输入、原始诊断或独立监控 JSON。旧报告缺少完整时间线时只标注各项最新记录，文件修改时间不代表崩溃时间。
- 使用 v1.8 主控的 `ctl incident` 或 `mendlan_incident` 只分析本次会话的已结束任务，返回 JSON。传入 at、可选 minutes 和非空 ids 整数数组，任务号 1–32 且不重复。先用 logs 的 around 查询并按需续页，结合已有 diagnose、crash、system、monitor 任务。其他类型会忽略，至少需要一种相关任务。不启动新采集，不接受路径，沿用 report 的 AI 授权、撤权、错误和大小限制。编号 1、2、3 仅作示例。
- `coverage` 按任务列出来源、状态、限制和原因。核对窗口不足、截断、采样缺口或拒绝访问。`timeline` 按 UTC 排序，含任务号、类型、分类及相对目标的毫秒偏移 offset_ms。监控使用实际采样偏移，嵌套 sample.offset_ms 相对监控起点。latest_only 指仅最新时间。observations 为窗口内观测数，重叠来源可能重复。最多保留最近目标时刻的 64 项，超出时 truncated 为 true。没有记录不能排除故障，时间相近不能证明因果。
