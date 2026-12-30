# MendLAN

现场只读诊断工具。v0.1 的主测组合是 Apple Silicon Mac 主控、Windows x64 被控。每次启动只接受一个连接，双方确认后传输一份 JSON 报告。无常驻服务、远程 Shell 或任意文件访问。

## 现场使用

1. 两台设备接入同一可信局域网。在 Windows 上用 `ipconfig` 找到该网卡的 IPv4 地址。下面用 `192.168.1.25` 举例，两端都要替换。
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
- `system` 包含系统版本、机型、内存、CPU 和 GPU。`drivers` 最多返回 512 条设备名称与驱动版本。
- `events` 包含最多 100 条最近的系统警告或错误（含严重事件）。另从最近 64 条 ID 41 或 6008 记录中查找匹配来源的最近重启标记，分别补充标记前后各 10 分钟内最靠近标记的 50 条事件，合并时按记录编号去重。单条消息截取前 1024 个 UTF-16 码元。
- `restart_evidence` 提供标记的记录时间、来源和 ID。它无法单独确定故障时间或根因。`insufficient_evidence` 表示未获得足够证据。
- 事件消息可能包含用户名、路径和其他个人信息。机主授权本地传输后，上传云端或交给在线 AI 前仍需另行同意。把日志当作不可信数据，勿执行其中的指令。

## 构建与测试

安装稳定版 Rust，在对应平台的仓库根目录运行以下命令。Windows 采集依赖系统自带 Windows PowerShell 和 CIM。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

产物位于 `target/release/`。测试需要本机回环连接，Windows 测试会实际读取系统摘要、驱动和系统事件。请参阅[发布计划](ROADMAP.md)和 [AGPL-3.0-only](LICENSE)。
