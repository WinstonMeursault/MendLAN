# MendLAN

[English](../README.md) | [中文 API](API.zh-CN.md) | [English API](API.md) | [下载](https://github.com/WinstonMeursault/MendLAN/releases)

面向现场维修的便携式局域网工具。v1.11 为 Windows、macOS 和 Linux 提供七个独立发布包。三端均可作为主控端和被控端。支持有人值守的限时会话，也保留单次诊断、文件传输和命令审批入口，无常驻服务。

运行 `mendlan inspect crash` 查看常见 Windows 停止码名称和崩溃文件修改时间，用 `mendlan incident` 对照附近事件。两项查询均不读取转储正文。

从 [v1.11.0 发布页](https://github.com/WinstonMeursault/MendLAN/releases/tag/v1.11.0) 分别下载两台设备对应的压缩包，核对 SHA256SUMS 后解压。程序未做开发者证书签名或 Apple 公证。首次使用建议以普通用户运行，保留系统安全提示。适用平台与已知限制见下文「选择下载包」。

## 离线体检

没有网络或不方便配对时，在本机网页点击「仅做本机体检」。查看九项检查结果，展开「查看完整导出内容」，核对后下载脱敏包。网页右上角可切换中英文，配色跟随系统。选择「清除并返回」会清除网页中的数据，下载文件仍保留。

也可以在待修机运行 `./mendlan checkup`，仅将预览输出到终端。要导出同次采样的数据，运行 `./mendlan checkup --export "离线体检.jsonl"`。用机主同意的方式把文件交给维修人员，在主控机执行 `./mendlan report "离线体检.jsonl" > repair.md`，或使用 `./mendlan diff before.jsonl after.jsonl > diff.md`（加 `--format summary` 输出 JSON）对比维修前后的两份脱敏体检包。包中仍有硬件型号和时间，分享前请复核。

## 硬件健康检查

用 `mendlan inspect disk` 查看可用的存储磨损和错误计数，`inspect hardware` 核对 CPU 与内存，`inspect battery` 读取电池健康度和充放电功率，`inspect performance` 查看实时读数。传感器可用性因平台而异，详见[字段与单位](API.zh-CN.md#read)。

## 调查指定时间的故障

例如机主说晚上九点半黑屏，在待修机上运行第一条。已有脱敏体检包或会话 JSONL 时，运行第二条只读取文件。请替换实际日期和时区。

```sh
mendlan incident --at 2026-12-30T21:30:00+08:00 --minutes 15
mendlan incident --at 2026-12-30T21:30:00+08:00 --input visit.jsonl --format markdown
```

配对时使用 [ctl 或 MCP](API.zh-CN.md#incident) 汇总已授权任务。先看采集限制，再判断时间关系。时间接近不能证明因果。

## 定位间歇卡顿

在待修机上启动采样，复现问题后查看趋势图。默认每 2 秒采一次，持续 120 秒。

```sh
mendlan monitor --interval 2 --duration 120 > performance.json
mendlan report performance.json > performance.md
mendlan report performance.json --format summary
```

在配对会话内可直接输入 `monitor --interval 2 --duration 120`。用 `join --save` 留存结果，并在同一会话另查事件索引，可在报告中按 UTC 对齐。[监控参数与平台限制](API.zh-CN.md#monitor)

## 跨工具使用同一次配对

待修机打开网页或使用 `host`。主控执行 `mendlan session 地址:端口`，当面核对五组配对码并确认。保持终端开启，在同一账户的另一个终端中用输出的会话编号替换 SESSION。

```sh
mendlan ctl SESSION inspect hardware
mendlan ctl SESSION status
mendlan ctl SESSION task 1
mendlan ctl SESSION diagnose --hours 48
mendlan ctl SESSION status
```

任务结束后运行 `mendlan ctl SESSION report 1,2`，编号替换为实际值。用 `mendlan ctl SESSION close` 结束会话。如需离线复核，先征得机主同意，启动时使用 `mendlan session ADDRESS --save visit.jsonl`。

接入 AI 时保留会话，在客户端使用 `mendlan mcp SESSION` 启动 stdio 服务。先和机主约定服务商与云端分享范围，再由机主在网页单独授权，或在 `host` 输入 `ALLOW AI`。机主可用 `denyai` 撤销。工具退出后配对仍然有效，结束配对或超时后编号失效。见[十四个工具和配置示例](API.zh-CN.md#mcp)。

## 机主使用本机网页

1. Windows 解压后双击 `mendlan.exe`，macOS 或 Linux 运行 `./mendlan gui`。不带参数也会打开默认浏览器。保留终端窗口。若没有自动打开，可在本机浏览器访问终端打印的完整链接。`gui --no-open` 仅打印链接。链接包含本次控制凭据，切勿转发或截图分享。
2. 选择与维修端相同的私有 IPv4 网卡和协助时长，按需勾选局域网发现，再点「开始等待连接」。只把页面显示的连接地址或复制的连接命令交给维修人员。127.0.0.1 只用于本机测试。
3. 维修人员使用 `./mendlan join 地址:端口`。若机主开启了公告，可先用 `./mendlan discover --sessions` 获取候选地址，与机主核实后再连接。
4. 现场核对全部五组字符。机主点击「五组一致，允许诊断」，维修人员在终端输入 `YES`。任一处不同就拒绝。会话默认只读，机主可以暂停、取消任务、逐条审批命令或结束协助。

网页资源内置，控制页面仅监听 127.0.0.1 的随机端口。首次打开限 2 分钟。刷新、关闭页面或页面心跳中断约 15 秒会退出程序，后台标签被浏览器休眠也可能触发。建议先点「结束协助」，再关闭页面。无图形环境时用下方命令行。

## 一次配对，连续诊断

双方使用 v1.11。下面以 Windows 待修机和 Mac 主控为例。把示例地址换成待修机的实际局域网 IP，保持两端终端打开。

1. 机主运行 `.\mendlan.exe host 192.168.1.25:49761 --minutes 30`。
2. 维修人员运行 `./mendlan join 192.168.1.25:49761`。
3. 对照两端的全部五组字符，确认设备、身份和诊断范围。匹配时双方在 60 秒内各自输入 `YES`。每次会话只接受一个主控，默认允许重复获取脱敏诊断摘要。
4. 在主控窗口逐行输入 `diagnose 1` 和 `diagnose 24`，可同时查询最近一小时和最近一天。用 `jobs` 查看状态，用 `cancel 2` 取消任务 2。结束时任一端输入 `close`。

### 按症状做只读检查

在本机运行 `./mendlan inspect disk`，Windows 用 `.\mendlan.exe inspect disk`。配对后的主控在 `join` 窗口输入 `inspect disk` 或直接输入 `disk`。先用 `capabilities` 查看状态中的 `inspect` 列表，它表示对端接受的查询，实际字段取决于设备和权限。旧版本没有该列表，主控会拒绝新查询。无需开启命令审批。

| 查询 | 可用证据与限制 |
| --- | --- |
| `system` | 系统构建和上次启动 UTC 时间，Windows 和 Linux 尝试读取固件版本 |
| `hardware` | 经过筛选的 CPU、GPU 和内存规格，Windows 另取显卡驱动版本、内存条容量及可用的主板型号 |
| `drivers` | Windows 检查当前设备的问题代码（最多 24 项）和重点类别驱动（最多 48 项，显示优先）。macOS 和 Linux 返回已加载模块统计与最多 48 条可用版本，不推断缺失驱动 |
| `disk` | Windows 本地卷容量和可用空间、物理盘健康和可用的 SMART 故障预测。用同一快照中的 partition_ids 和 disk_id 关联，不按下标配对。Mac 查询系统卷和 SMART 状态，Linux 查询根卷和块设备，支持可选 NVMe 计数 |
| `battery` | 电量、循环次数、设计和满充容量。单位见字段后缀，同一电池、同一单位才可比较。Windows 优先查看 batteries 中各临时编号对应的数据。没有电池可能返回 `no_data` |
| `performance` | CPU、内存和磁盘吞吐快照。Mac 内存取 top 的近似值，磁盘取 iostat 首盘。各项分时采样，不能据此判断长期负载 |
| `crash` | Windows 最近 720 小时最多 16 条 WER 系统错误检查记录，代码为十进制，另查默认位置的转储文件概况。Mac 统计系统诊断目录的 .panic，Linux 统计 /var/crash 下的 .crash。这些文件统计不受事件时间窗限制。不读文件内容、不返回文件名 |
| `network` | 统计接口和 IPv4、IPv6 地址数量，分别检查两种地址族的网关及 DNS 配置，不返回地址，不探测其他设备 |

例如黑屏后重启，先输入 `diagnose 24` 和 `crash`。确认相关时间后再查 `hardware`、`drivers`。每次最多运行两项，按任务号关联结果。新查询单项预算 25 秒，结果上限 20 KiB。任务开始后机主可在网页查看类别并取消。

本机专项失败返回非零状态及 JSON 的 `error`。会话中检查 `failed.reason`。常见值有 `access_denied`、`component_missing`、`timeout`、`invalid_data`、`result_too_large` 和 `collection_failed`。还应检查 `issue`、`issues`、缺失或为 null 的字段。无权读取、没有匹配记录和未支持的检测都不能证明设备健康。

### 按故障时间查日志

本机执行 `./mendlan logs --hours 1`，Windows 用 `.\mendlan.exe logs --hours 1`。持续会话中先查看 `capabilities` 返回的 `logs`，为 true 时可直接输入下列命令。时间按待修机时钟计算，返回 UTC。

```text
logs --around 2026-12-20T15:32:00+08:00 --minutes 10
logs --from 2026-12-20 --to 2026-12-22 --limit 20
logs --from 2026-12-20T00:00:00+08:00 --to 2026-12-21T00:00:00+08:00 --level error
```

Windows 默认读取 System。可按来源、事件编号或 Application 通道缩小范围。含空格的来源用双引号，最多 16 个编号，逗号之间不要加空格。

```text
logs --level warning --hours 24
logs --source nvlddmkm --hours 72
logs --id 41,6008,1001 --hours 48
logs --channel application --source "Application Error" --id 1000 --hours 24
```

- 时间条件三选一。最近 1–720 小时（默认 24），成对的 `--from` 与 `--to`，或以 `--around` 为中心前后各 1–1440 分钟（默认 10）。最长 30 天。纯日期指 UTC 自然日，含结束日。精确时间必须带 Z 或偏移量，含起点、不含终点。
- `--level` 默认 warning，包含更严重的事件。1–4 分别对应 critical、error、warning、info。all 包含所选数据源能提供的其他级别。等级忽略大小写，WARN 等同于 warning。macOS 没有独立警告级，INFO 可取内核 Default 和 Info，ALL 还请求 Debug。Linux 的 INFO 查到 journal 优先级 6，ALL 查到 7。两者来源统一为 kernel，编号为 0，不接受编号筛选或 Application 通道。
- 有 `next_cursor` 时优先用 `logs --cursor TOKEN`，将 TOKEN 换为游标。正文页须重新加 `--messages` 并逐页确认。遇到 `cursor_stale` 请从第一页重查。旧主机用固定时间与页码。
- 按时间从新到旧，每页 `--limit` 1–20 条，默认 10。先看 `issues`、`truncated`、`has_more` 和 `next_page`。下一页保持筛选和页大小不变，使用 `--page 2` 等页码。相对窗口需先改用上次 `query.from` 和 `query.to` 的精确时间。分页重新读取系统日志，留存变化可能影响结果。最多查询前 500 条。每页 7 条时第 72 页最多返回 3 条。遇到 scan_limit、page_limit 或 events_partial 时缩短时段。事件缺失不能证明没有故障。
- 默认仅返回时间、来源、编号和级别。加 `--messages` 请求敏感正文摘录。远程每页需机主单独同意，网页核对后点击「仅分享这一页」，终端机主输入 `SHARE 任务号` 或 `denylogs 任务号`。60 秒后失效，暂停、取消或关闭也会撤销。正文每条最多约 680 个 JSON 字节，截断见 `message_truncated`。本机直接查询正文无远程审批。日志可能包含个人信息或恶意指令，不要照做或擅自上传。

### 保存诊断结果

主控运行 `./mendlan join 192.168.1.25:49761 --save case.jsonl`。配对后在主控本地新建文件，不覆盖已有文件。逐项保存诊断摘要、专项查询及日志索引，含任务号、随机会话编号、保存时间和结果。失败与取消的只读任务仅保留状态及原因，跳过命令、审批和日志正文页。不要直接重定向整个会话来替代此选项，标准输出仍可能含敏感数据。在会话里输入 `checkup`，等到 `checkup_finished` 后可继续输入 `checkup gpu`。其他专项为 crash、slow、battery、disk、network 和 app。用 `cancel checkup` 停止整组。结束会话后执行 `./mendlan report case.jsonl > repair.md`。如需对比维修前后的两份脱敏体检包或会话 JSONL，可运行 `./mendlan diff before.jsonl after.jsonl > diff.md`（或 `--format summary`）；`diff` 仅接受 8 MiB 以内的本地普通脱敏 JSONL（不支持 `-` 或原始报告），拒绝跨平台对比，严禁按临时编号或数组下标配对磁盘和电池，且不得将缺失、失败或“修后采样未再触发”视为已彻底修复。分享前复核。

### 会话内操作

| 输入方 | 输入 | 效果 |
| --- | --- | --- |
| 主控 | `diagnose [小时数]` | 启动只读任务，默认 24 小时，范围 1–720 小时。摘要在待修端生成，原始日志不随诊断结果传出 |
| 双方 | `status` 或 `jobs` | 查看会话剩余时间、权限、待审批请求和任务状态 |
| 双方 | `cancel 任务号` | 只取消指定的运行中任务 |
| 机主 | `pause` | 取消全部任务，清除待审批请求并暂停受理 |
| 机主 | `resume` | 恢复只读诊断，先前的命令权限不会恢复 |
| 机主 | `review` | 接收逐条命令提案，每条均需另外批准 |
| 机主 | `readonly` | 撤销命令权限，取消运行中的命令并清除待审批请求，保留诊断 |
| 双方 | `close` | 结束会话，停止运行中任务，再次连接需重新配对 |

**命令示例**　机主输入 `review` 后，维修人员可输入 `exec echo ready`。机主核对完整命令、权限和目标 Shell，按提示输入 `RUN 1` 或 `deny 1`。机主同意后，维修人员复核返回的提案再输入 `RUN 1`。管理员会话双方改用 `RUN ADMIN 1`。每一步各有 60 秒。始终使用屏幕显示的提案号。提案号只用于审批，成功启动后使用 `started` 中的任务号取消。一次只接受一项待审批提案。

- 主控标准输出是 JSON Lines，每行一个事件。按任务号 `id` 关联 `started`、`completed`、`failed` 和 `cancelled`。命令完成后检查 `result.exit_code`，标准输出和错误输出各保留前 2048 字节，超出时 `truncated` 为真。命令输出没有脱敏，完整实时输出使用原有单次模式。
- 每次会话最多启动 32 项任务，同时最多 2 项，满载时拒绝新任务，不自动排队或重试。结果只发送一次，`jobs` 保留状态。不要在命令、提案或输出中包含密码，也不要将命令结果自动交给云端 AI。
- 配对后开始计时，默认 30 分钟，可设 1–120 分钟。会话到期、标准输入关闭、心跳中断或任一端退出时停止会话。取消不能回滚已发生的修改，强制终止进程或系统服务接管的工作可能需要人工复核。使本地暂停、撤权和取消不再等待对端发送完整请求。网页显示「已请求取消」时仍在停止任务，请等到「任务已停止」。用 `close` 正常结束。
- 持续会话可在 `host` 后加 `--announce`，主控使用 `discover --sessions`。不加 `--sessions` 仅查找单次诊断。文件仍用独立配对和本机指定的路径。持续会话不保存登录凭据，不支持无人值守重连。

## 单次诊断快速开始

1. 待修机在可信局域网中运行 `.\mendlan.exe serve 192.168.1.25:49761 --announce`。把示例地址换成本机实际网卡地址。macOS 和 Linux 使用 `./mendlan`。
2. 主控运行 `./mendlan discover`，将 JSON 数组中的候选地址与机主屏幕核对。程序不主动连接候选设备。
3. 主控运行 `./mendlan connect 192.168.1.25:49761 --hours 24 --format summary`。现场核对两端全部五组字符，均匹配时双方各自输入 `YES`。主控输出脱敏 JSON。
4. 向机主交付中文报告时可将上一步的 `summary` 换为 `markdown`。需要两种格式且要引用同一次采集时，请在获得许可后保存一份原始 JSON，再按下文离线转换。

### 发现不到设备

网页勾选发现或命令行 `serve`、`host` 加上 `--announce` 才会公告。等待期间每约 700 毫秒向所选私有 IPv4 网络发送 UDP 49760 公告，使用组播 239.255.77.76 和可用的子网广播。负载仅包含固定服务标识和 TCP 端口，同网段能看到发送端 IP。收到首个 TCP 连接后停止公告。公告不证明设备身份，也不授予访问权限。

默认收听 3 秒，可用 `./mendlan discover --seconds 5 --interface 192.168.1.30` 指定主控机网卡。公告可能被热点、VPN 或防火墙过滤，空数组并不证明设备离线。可直接使用机主提供的地址和端口。IPv6 仅支持手动连接。若直连也失败，检查热点客户端隔离、网卡和防火墙，必要时换用其他可信局域网或网线。若批准已过期或连接被其他设备占用，重新启动监听并重新核对配对码。

### 脱敏报告与 Codex

`diagnose` 与 `connect` 默认保留原始 JSON 输出。指定 `--format summary` 或 `--format markdown` 时，输出包含平台、系统版本、内存、经筛选的 CPU 和 GPU 型号、最多 24 项有版本的驱动、UTC 时间和预设故障线索。过滤器仅按字段、字符与产品家族筛选，不保证匿名。未知型号可能被省略。未直接复制日志正文、主机名、个人路径或设备序列号。分享前请复核硬件和故障信息。

**远程数据边界**　会话中的 `diagnose` 只传摘要。单次模式 `connect` 在主控端脱敏。若原始数据不能离开待修机，请在待修机运行 `mendlan diagnose --hours 24 --format summary`。机主同意本地诊断不代表同意向在线 AI 分享信息。

已有原始文件时，可在本地运行以下命令。只使用未占用的输出文件名，避免覆盖原件。

```sh
umask 077
./mendlan report case.json --format summary > summary.json
./mendlan report case.json > repair.md
```

`report` 支持 8 MiB 以内的原始 JSON、离线体检包或单次会话 JSONL，输入 `-` 可从标准输入读取。摘要和 Markdown 不能当作原始输入。预设规则覆盖异常重启、错误检查、硬件、显示、存储及部分内核事件。每组记录保留最近一条的 UTC 时间及原始 `events` 数组下标（从 0 开始）。另有 `timeline` 按 UTC 升序列出最近 64 条已识别记录，超过时在 `issues` 提示。缺少匹配记录无法证明设备正常；报告不自动认定故障根因或维修结果。

项目内置 [MendLAN Skill](https://github.com/WinstonMeursault/MendLAN/blob/dev/.agents/skills/mendlan/SKILL.md)。在其他项目使用时，从 Release 下载 `MendLAN-v1.11.0-codex-skill.zip`，将解压出的 `mendlan` 文件夹放到该项目的 `.agents/skills/`。参阅 [Codex 技能目录](https://learn.chatgpt.com/docs/build-skills)。另行准备可信的 CLI 程序，并告知 Codex 其路径。获得机主云端分析许可后，可在该项目对话中使用以下请求。

> $mendlan 请分析本地 case.json，只读取脱敏摘要，核对昨晚黑屏前后的事件并生成维修报告，不修改系统。

## 选择下载包

在 [Releases](https://github.com/WinstonMeursault/MendLAN/releases) 下载与**当前这台电脑**匹配的压缩包。两台电脑可以使用不同架构。文件名形如 `MendLAN-v1.11.0-windows-arm64.zip`。

| 系统 | 设备或系统类型 | 包名后缀 |
| --- | --- | --- |
| Windows | Intel / AMD 64 位系统 | `windows-x86_64` |
| Windows | 32 位 x86 系统 | `windows-x86` |
| Windows | Windows on Arm 64 位系统 | `windows-arm64` |
| macOS | Apple Silicon | `macos-arm64` |
| macOS | Intel | `macos-x86_64` |
| Linux | `uname -m` 显示 x86_64 | `linux-x86_64` |
| Linux | `uname -m` 显示 aarch64 | `linux-arm64` |

- Windows 在“设置 → 系统 → 系统信息”查看系统类型。优先选择原生架构。32 位包在 x64 Windows 的 WOW64 环境测试，尚未验证纯 32 位系统。WOW64 下优先使用原生系统 PowerShell。
- Mac 在“关于本机”查看处理器。Intel 与 Apple Silicon 分包，最低部署目标均为 macOS 11.0。部署目标不等同于在每个旧版本上完成实测。
- Linux 使用静态 musl 构建。Ubuntu 24.04 两种架构运行全套 CLI 测试。Debian、Fedora、Alpine 两种架构及 Arch Linux x86_64 的容器检查涵盖启动和系统摘要。精简环境缺少日志或显卡工具时，请查看 `issues`。

## 选择角色

在待修机上启动左列的监听，在维修人员电脑上用右列发起连接。所有地址都指向待修机。Windows 在 PowerShell 中使用 `.\mendlan.exe`，macOS 和 Linux 在终端中使用 `./mendlan`。如果解压工具移除了执行权限，核验发布包后可在解压目录运行 `chmod +x mendlan`。

| 操作 | 待修机 | 维修人员电脑 |
| --- | --- | --- |
| 持续会话 | `gui` 或 `host` | `join` |
| 只读报告 | `serve` | `connect` |
| 传给待修机 | `accept` | `upload` |
| 取回文件 | `offer` | `download` |
| 授权任务 | `maintain` | `exec` |

单次命令沿用 v0.3 协议，双方均需使用 v0.3 或更新版本。v0.2 的诊断及文件传输协议保留。

### 持续会话兼容性

v1.0 的首个状态和后续 `capabilities` 返回 `protocol: 1` 和程序版本 `version`。同一协议的可选功能以 `inspect` 和 `logs` 声明为准，不要从版本号推测权限。主控遇到不支持的显式协议号、缺失的初始状态或格式错误会退出。旧版没有协议字段时按原有状态格式兼容，不会为未声明的功能自动切换到 Shell。

- v0.6 和 v0.7 可使用基本持续会话，v0.7 增加持续会话发现和本机网页。
- v0.8 增加专项检查，v0.9 增加日志窗口和主控端保存。两端同时升级到 v1.0 可获得完整检查和导出保护。
- 保存文件可能包含硬件组合、软件来源和时间。v1 主控遇到带有已知敏感字段的混合结果会跳过整条并在标准错误提示。保存文件仍须当作私人、不可信数据。

## 保存原始只读诊断

1. 两台设备接入同一可信局域网。在待修机上查看该网卡的 IPv4 地址，可用 Windows 的 `ipconfig`、macOS 的网络设置或 Linux 的 `ip addr`。下面用 `192.168.1.25` 举例，两端都要替换。
2. 在待修电脑的 PowerShell 里运行以下命令。保持窗口打开。

   ```powershell
   .\mendlan.exe serve 192.168.1.25:49761
   ```

3. 在 Mac 终端中运行以下命令。报告写到当前目录，选择一个未用过的文件名。

   ```sh
   umask 077
   ./mendlan connect 192.168.1.25:49761 --hours 24 > report.json
   ```

4. 现场核对两端显示的全部五组字符，确认对方身份和采集范围。两端都在 60 秒内输入 `YES` 才会继续。不匹配时立即拒绝，重新启动并核对。不要通过脚本自动确认未知设备。
5. 采集期间机主可以按回车撤销。已发出的数据无法收回。主控端退出码为零后再读取报告。拒绝或失败时，Shell 重定向可能留下空文件。再次查询需要重新配对。

连接超时时检查网卡地址、热点客户端隔离和防火墙策略。程序不会修改防火墙。仅在本机采集可运行 `mendlan.exe diagnose --hours 24`。时间范围为 1–720 小时，默认 24 小时。

## 阅读报告

- `coverage` 给出来源、时间、实际条数、截断状态和限制原因。摘要中的 `timeline_truncated` 单独标记时间线展示上限。请用 v1.0.1 或更高版本转换新原始报告。
- `start` 和 `end` 是 UTC 时间。先看 `issues`，区分无匹配事件和访问失败。
- `system` 包含系统版本、机型、内存、CPU 和可用的 GPU 信息。`drivers` 最多返回 512 条。各平台的驱动和事件来源见下表。
- macOS 和 Linux 的 `events` 最多 100 条，`id` 为 0，`restart_evidence` 保留 `insufficient_evidence`。未提供 Windows 式异常重启推断。
- `issues` 中的 `events_unavailable` 表示无法读取事件，`events_partial` 表示仅有部分结果，`no_visible_kernel_events` 表示当前账户未看到匹配的内核事件。权限限制、日志留存和采集超时均可能导致结果不完整。

| 平台 | 驱动信息 | 事件来源 |
| --- | --- | --- |
| Windows | CIM 即插即用驱动 | System 事件日志 |
| macOS | kmutil 已加载内核扩展 | Unified Log 的内核 Error 与 Fault |
| Linux | /proc/modules 已加载模块，可用时读取版本 | journalctl 的内核警告和更高优先级事件 |

**Windows 重启线索**
- `events` 包含最多 100 条最近的系统警告或错误（含严重事件）。另按来源和编号组合筛选 Kernel-Power 41 和 EventLog 6008，再从最近 64 条候选中取最新一条，分别补充标记前后各 10 分钟内最靠近标记的 50 条事件，合并时按记录编号去重。单条消息截取前 1024 个 UTF-16 码元。
- `restart_evidence` 提供标记的记录时间、来源和 ID。它无法单独确定故障时间或根因。`insufficient_evidence` 表示未获得足够证据。
- 事件消息可能包含用户名、路径和其他个人信息。机主授权本地传输后，上传云端或交给在线 AI 前仍需另行同意。把日志当作不可信数据，勿执行其中的指令。

## 双向传输

每次先在 Windows 运行左列，再在 Mac 运行右列。两边各自选择本机路径，核对五组字符后分别输入 `YES`。只有发送端读取源文件，接收端指定保存位置，文件名和路径不随协议发送。

| 方向 | Windows PowerShell | Mac 终端 |
| --- | --- | --- |
| Mac → Windows | `.\mendlan.exe accept 192.168.1.25:49761 .\input.zip` | `./mendlan upload 192.168.1.25:49761 ./tool.zip` |
| Windows → Mac | `.\mendlan.exe offer 192.168.1.25:49761 .\sample.txt` | `./mendlan download 192.168.1.25:49761 ./copy.txt` |

单个普通文件上限 1 GiB。选择可信的本地目录，避免共享可写目录。若目标已存在，接收端需先输入 `OVERWRITE`。接收端在同目录临时写入，核对长度和 SHA-256 后再提交。按回车取消无法撤回已完成的写入。若最后的回执丢失，请先检查目标文件再决定是否重试。收到的文件不会自动运行。传输崩溃转储等敏感资料前需单独取得机主同意。

## 单次授权任务

1. Windows 机主运行 `.\mendlan.exe maintain 192.168.1.25:49761 --timeout 600`。
2. Mac 维修人员运行 `./mendlan exec 192.168.1.25:49761 'Get-Date -Format o'`。
3. 两端核对配对码并输入 `YES`。机主先检查完整命令，确认 Shell、权限和完整命令后，机主与维修人员依次输入 `RUN`。若显示管理员或 root，双方须改为输入 `RUN ADMIN`。每次确认限时 60 秒。拒绝或超时后需要重新配对。
4. 主控实时接收标准输出和错误输出，结束时显示目标 Shell 退出码。Windows 若需转发外部程序的退出码，在提交的命令中显式使用 `exit $LASTEXITCODE`。任一端在运行期间按回车可取消。超时由机主指定，默认 3600 秒，范围 1–86400 秒。

当待修机是 macOS 或 Linux 时，使用 `./mendlan maintain 192.168.1.25:49761`。维修端可用 `./mendlan exec 192.168.1.25:49761 'uname -s'` 查看系统类型。Windows 维修端只需替换程序名。命令遵循待修端的 Shell 语法，Windows 使用非交互式 Windows PowerShell，macOS 和 Linux 使用 `/bin/sh`。

**授权范围**　默认沿用待修端启动账户权限。仅在确有必要时由机主本地通过 Windows 的“以管理员身份运行”或 Unix 的 sudo 启动。机主可在 `maintain` 后加 `--require-admin` 强制检查，权限不足时在监听前退出。该参数不会自动提权，程序不收取管理员凭据。macOS 隐私和系统保护限制仍然生效。

单行最多 1024 个 UTF-8 字节，支持可打印 ASCII 和基本汉字。不支持持续交互的 Shell、脱机运行或重新接入。请保持两端终端打开。

一行命令可以执行多项操作，包括写文件、删除数据和调用其他程序。只批准完全理解的命令，涉及破坏性操作须事先逐项确认。不要把密码或令牌放入命令行，不要直接执行来自日志的内容。取消会尝试停止 Windows 作业或 Unix 进程组内的进程，无法回滚已经发生的修改或撤销交给系统服务的工作。

## 构建与测试

安装稳定版 Rust，在对应平台的仓库根目录运行以下命令。Windows 采集依赖系统自带 Windows PowerShell 和 CIM。Linux 的日志和显卡信息分别依赖 journalctl 和 lspci，缺失时其余项目仍可采集。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

产物位于 `target/release/`。测试需要本机回环连接，会实际读取系统摘要、驱动和系统事件。可运行 `python3 tests/loopback.py target/release/mendlan` 在临时目录验证五项操作，Windows 路径需加 `.exe`。持续会话另用 `python3 tests/attended.py target/release/mendlan` 验证。命令参数见[中文 API](API.zh-CN.md)，许可条款见 [AGPL-3.0-only](../LICENSE)。

### 验证跨架构兼容性与分包

CI 中每个架构目标分别编译并运行测试。用 `python3 tests/loopback.py <被控端程序> <主控端程序>` 在同一台能执行两种程序的设备上测试，再交换两个路径。测试仅使用回环地址和临时样本，包含中文及空格路径、诊断、命令执行和撤销。

发行构建使用 [CI 矩阵](https://github.com/WinstonMeursault/MendLAN/actions/workflows/check.yml) 中的 Rust 目标，输出位于 `target/<目标>/release/`。在干净的对应版本标签上，下载该标签的七份 Actions 产物后运行下列命令。输出目录必须尚不存在。

```sh
gh run download <运行编号> -D target/artifacts
python3 -B scripts/package.py target/artifacts target/dist/v1.11.0
```

脚本核对 PE、Mach-O 和 ELF 文件头，分别打包程序、许可证与使用说明，并生成 Codex Skill、对应源码包和 `SHA256SUMS`。下载后在同一目录运行 `shasum -a 256 -c SHA256SUMS`（macOS）或 `sha256sum -c SHA256SUMS`（Linux）可校验整套附件。Windows 可运行 `Get-FileHash .\文件名.zip -Algorithm SHA256` 对照单个摘要。
