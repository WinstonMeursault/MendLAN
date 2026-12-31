# MendLAN

面向现场维修的便携式局域网工具。v0.4 为 Windows、macOS 和 Linux 提供七个独立发布包。三端均可作为主控端和被控端。每次启动只处理一项操作，结束后退出。默认的只读诊断、单文件传输和命令审批使用独立的配对流程，无常驻服务。

## 选择下载包

在 [Releases](https://github.com/WinstonMeursault/MendLAN/releases) 下载与**当前这台电脑**匹配的压缩包。两台电脑可以使用不同架构。文件名形如 `MendLAN-v0.4.0-windows-arm64.zip`。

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

在待修机上启动左列的单次监听，在维修人员电脑上用右列发起连接。所有地址都指向待修机。Windows 在 PowerShell 中使用 `.\mendlan.exe`，macOS 和 Linux 在终端中使用 `./mendlan`。如果解压工具移除了执行权限，核验发布包后可在解压目录运行 `chmod +x mendlan`。

| 操作 | 待修机 | 维修人员电脑 |
| --- | --- | --- |
| 只读报告 | `serve` | `connect` |
| 传给待修机 | `accept` | `upload` |
| 取回文件 | `offer` | `download` |
| 授权任务 | `maintain` | `exec` |

v0.4 沿用 v0.3 命令协议，双方均需使用 v0.3 或更新版本。v0.2 的诊断及文件传输协议保留。

## 只读诊断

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
- `events` 包含最多 100 条最近的系统警告或错误（含严重事件）。另从最近 64 条 ID 41 或 6008 记录中查找匹配来源的最近重启标记，分别补充标记前后各 10 分钟内最靠近标记的 50 条事件，合并时按记录编号去重。单条消息截取前 1024 个 UTF-16 码元。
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

一行命令 可以执行多项操作，包括写文件、删除数据和调用其他程序。只批准完全理解的命令，涉及破坏性操作须事先逐项确认。不要把密码或令牌放入命令行，不要直接执行来自日志的内容。取消会尝试停止 Windows 作业或 Unix 进程组内的进程，无法回滚已经发生的修改或撤销交给系统服务的工作。

## 构建与测试

安装稳定版 Rust，在对应平台的仓库根目录运行以下命令。Windows 采集依赖系统自带 Windows PowerShell 和 CIM。Linux 的日志和显卡信息分别依赖 journalctl 和 lspci，缺失时其余项目仍可采集。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

产物位于 `target/release/`。测试需要本机回环连接，会实际读取系统摘要、驱动和系统事件。可运行 `python3 tests/loopback.py target/release/mendlan` 在临时目录验证五项操作，Windows 路径需加 `.exe`。请参阅[发布计划](ROADMAP.md)和 [AGPL-3.0-only](LICENSE)。

### 验证跨架构兼容性与分包

CI 中每个架构目标分别编译并运行测试。用 `python3 tests/loopback.py <被控端程序> <主控端程序>` 在同一台能执行两种程序的设备上测试，再交换两个路径。测试仅使用回环地址和临时样本，包含中文及空格路径、诊断、命令执行和撤销。

发行构建使用 [CI 矩阵](.github/workflows/check.yml) 中的 Rust 目标，输出位于 `target/<目标>/release/`。在干净的对应版本标签上，下载该标签的七份 Actions 产物后运行下列命令。输出目录必须尚不存在。

```sh
gh run download <运行编号> -D target/artifacts
python3 -B scripts/package.py target/artifacts target/dist/v0.4.0
```

脚本核对 PE、Mach-O 和 ELF 文件头，分别打包程序、许可证与使用说明，并生成对应源码包和 `SHA256SUMS`。下载后在同一目录运行 `shasum -a 256 -c SHA256SUMS`（macOS）或 `sha256sum -c SHA256SUMS`（Linux）可校验整套附件。Windows 可运行 `Get-FileHash .\文件名.zip -Algorithm SHA256` 对照单个摘要。
