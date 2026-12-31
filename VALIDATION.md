# MendLAN v1.0.0 验收记录

验收范围为机主在场、临时配对的电脑诊断。跨机测试使用与发布标签同一份程序源码。候选包取自 [CI 构建](https://github.com/WinstonMeursault/MendLAN/actions/runs/52991890567) 的 Windows x64、Linux x64 产物和本机编译的 macOS ARM64 产物。其后只增补测试、工作流和文档。各平台最终构建记录见 GitHub Release。

## 现场操作

| 主控端 ↓ / 被控端 → | Windows x64 | macOS ARM64 | Arch Linux x64 |
| --- | --- | --- | --- |
| Windows x64 | 回环通过 | 局域网通过 | Tailscale 通过 |
| macOS ARM64 | 局域网通过 | 回环通过 | Tailscale 通过 |
| Arch Linux x64 | Tailscale 通过 | Tailscale 通过 | 回环通过 |

- 每组用受控测试进程比对全部五组字符后配对。验证会话版本、初始只读、拒绝命令、系统摘要和无正文日志索引、暂停时拒绝请求、恢复、双端审批固定输出、取消等待任务、撤销权限及关闭。Mac 作主控时对两个远端额外验证了关闭主控进程后被控端退出。
- 各方向单独配对传输 131073 字节随机样本。回收后逐字节比较，九份均一致。未传输用户文件、日志正文或崩溃转储。远端临时目录已清理。没有请求额外提权或更改防火墙。
- 实机系统为 Windows 构建 26200、macOS 27.3.1 和 Arch Linux。Tailscale 仅为验收提供已有网络连接。无公网中继或常驻访问功能。

## 协议、权限与隐私

- 在 Apple 芯片 Mac 上核验 v0.6.0、v0.7.0、v0.8.0、v0.9.0 旧包摘要后，逐个与 v1 程序交换主控和被控角色。八种组合通过核码、暂停、拒绝诊断、恢复与关闭。对未声明的专项检查和日志能力，v1 主控在本地拒绝请求。单元测试另覆盖未知协议号和无效状态。未声称旧版本能使用全部新功能。
- 真实时间测试覆盖本机网页丢失心跳、配对超时及一分钟会话到期。Chromium 无头测试覆盖拒绝配对、重新配对、系统摘要、拒绝日志正文、拒绝命令、暂停恢复、窄屏布局和关页退出。最终 JSONL 只含一项系统摘要。
- 复查了取数范围、日志授权、导出、文件路径、任务撤销和关闭清理。模拟数据验证了嵌套的日志消息、命令输出或序列号字段会使整条结果跳过保存。过滤不能识别任意字符串中的个人信息。分享前仍需复核和授权。
- 本机通过 50 个 Rust 测试、4 个打包单元测试和 loopback、snapshots、logs、gui、attended、discovery 六组脚本。另在独立临时目录验证含中文和空格路径的程序启动、配对和清理。

## 复验方式

在仓库根目录完成 README 中的构建步骤。下列命令使用本机回环地址。Windows 的程序路径加 .exe。旧版程序须由操作者事先核验来源。浏览器脚本需要 Playwright 和 Chromium，可以用第二个参数指定 Chromium 路径。

```sh
python3 tests/portable.py target/release/mendlan
python3 tests/expiry.py target/release/mendlan
python3 tests/browser.py target/release/mendlan
python3 tests/compat.py target/release/mendlan /path/to/verified/legacy/mendlan
```

干净目录测试只复制程序、README 和许可证。托管运行器和容器覆盖范围见 README。没有逐一重装所有系统，未在纯 32 位 Windows、各版旧 macOS 或每种浏览器上实测，也未进行证书签名、公证或独立第三方安全审计。
