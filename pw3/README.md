# Kindle Paperwhite 3（PW3）目标

这是同一仓库中的 PW3 变体，与 Oasis 目标共享根目录的字体、musl stubs 与构建约定；它使用独立的 launcher、reader、发送服务和 Slint framebuffer 后端，保留 PW3 自己的电源/休眠/触摸实现，不复制 Oasis 的硬件 profile 或二进制。

## 功能

- 书架与阅读器：网格/列表书架、封面缓存、TXT/MD/EPUB/MOBI6/KF8 解析、目录、排版设置、进度保存、睡眠封面。
- PW3 设备后端：framebuffer 刷新、触摸、电源键、前光、电池显示与休眠。
- `kindle-send`：局域网 HTTP 上传服务，可把电子书发送到 PW3 的 `documents/inbox`。
- 内置字体：仅使用 SIL OFL 1.1 的 Noto Sans SC Bold（与 Oasis 目标共享 `assets/fonts`）。专有 Kindle 原厂字体不随公共仓库分发；私有设备上的原厂字体方案不包含在这里。

## 构建

在 Windows 上使用仓库根目录脚本：

```powershell
.\tools\build-pw3.ps1 -Offline
```

可用参数：

| 参数 | 作用 |
| --- | --- |
| `-Offline` | 使用 Cargo 离线缓存 |
| `-TargetRoot <路径>` | 指定构建缓存根目录。路径包含中文或空格导致 MinGW 链接器出错时，放到 ASCII 路径，如 `D:\kindle-rust-build` |
| `-Crate launcher` / `-Crate reader` / `-Crate send` | 只构建单个目标 |

示例：

```powershell
.\tools\build-pw3.ps1 -Offline -TargetRoot D:\kindle-rust-build
.\tools\build-pw3.ps1 -Crate launcher
.\tools\build-pw3.ps1 -Crate reader
.\tools\build-pw3.ps1 -Crate send
```

构建产物位于 `target/pw3-launcher/armv7-unknown-linux-musleabihf/release/kindle-launcher`、`target/pw3-reader/.../kindle-reader`、`target/pw3-send/.../kindle-send`。脚本和 pw3 源目录都使用仓库根目录的 `rust/musl-stubs`。

手动构建需要 Rust 稳定版、`armv7-unknown-linux-musleabihf` 目标和 `rust-lld`，并按 `tools/build-pw3.ps1` 设置 `CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER`、`RUST_FONTCONFIG_DLOPEN=1` 和 `RUSTFLAGS=-L native=<repo>/rust/musl-stubs`。

## 设备端文件

在 PW3 用户分区准备 `/mnt/us/kindle-rust/`：

```text
bin/kindle-launcher
bin/kindle-reader
bin/kindle-send
scripts/session.sh
scripts/autostart-runner.sh
config/reader-font.txt      （内容 hei，默认思源黑体）
```

`pw3/scripts/device/emergency.sh` 复制为 `/mnt/us/emergency.sh`，由已越狱设备的 KMC/KUAL 启动钩子在 `framework_ready` 执行；`kindle-rust-autostart-on.sh` 创建自动启动标记，`kindle-rust-autostart-off.sh` 停用自动启动。

具体越狱环境不同，启动钩子位置需要按设备实际情况调整。运行前先备份用户分区，并保留原厂系统回滚方式。

## 字体与许可

- 公共 PW3 版本：Noto Sans SC Bold（SIL OFL 1.1，见 `assets/fonts/OFL.txt`）。
- PW3 的 `slint-backend-kindle-patched` 保留上游 MIT / Apache-2.0 许可文件。
- 项目整体许可为 GPL-3.0-only，详见根目录 `LICENSE` 与 `THIRD-PARTY.md`。

## 相关文档

- [根 README](../README.md)：项目概览与支持机型。
- [docs/BUILD.md](../docs/BUILD.md)：Oasis 目标的构建（流程可对照参考）。
- [docs/INSTALL.md](../docs/INSTALL.md)：Oasis 目标的安装与回滚。
- [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md)：Oasis 目标的模块划分。
