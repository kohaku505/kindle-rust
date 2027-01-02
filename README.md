# Kindle Rust Bookshelf

把越狱后的 Kindle 变成一套自制的电子墨水书架与阅读器：用 **Rust + Slint** 直接操作 framebuffer 渲染界面，不依赖原厂 Java UI。

> 社区实验项目，与 Amazon、Slint 等没有关联或官方支持。运行需要越狱环境，请先在可恢复的设备上备份并验证。两个目标均在固件 `5.16.2.1.1` 上开发和验证。

## 支持机型

| 机型 | 代码入口 | 已验证固件 | 说明 |
| --- | --- | --- | --- |
| Kindle Oasis 1（Wi‑Fi） | `rust/`、`scripts/device/` | `5.16.2.1.1` | 含实体翻页键、姿态感应与横竖屏旋转切换 |
| Kindle Paperwhite 3 | `pw3/` | `5.16.2.1.1` | 独立 launcher / reader / 局域网发送服务与后端 |

两个目标使用各自独立的二进制、设备脚本和用户分区目录（`/mnt/us/kindle-oasis/` 与 `/mnt/us/kindle-rust/`），互不通用，请按机型选择对应目录。

## 功能

- **书架**：网格/列表视图、封面缓存、最近阅读记录、按屏幕方向自适应排版。
- **阅读器**：TXT、MD、EPUB、MOBI、KF8，含目录、排版设置、进度保存与休眠封面。
- **电子墨水后端**：framebuffer 刷新控制、触摸、实体翻页键（Oasis）、电源键、亮度、电池、Wi‑Fi 与休眠。
- **旋转（Oasis）**：默认只跟随竖屏正向/倒向（0°/180°）；可在设置中开启横屏旋转（90°/270°）。
- **局域网传书**：PW3 内置 `kindle-send` 上传服务；Oasis 的 `scripts/device/kindle-send-*.sh` 提供对应的启动/停止脚本（需设备上有 `kindle-send` 二进制）。
- **字体**：默认阅读字库为 SIL OFL 1.1 的 Noto Sans SC Bold，也可从设备用户分区加载自己的外部字体。

## 使用前提

- 设备已完成越狱，且具备在 `framework_ready` 执行 `/mnt/us/emergency.sh` 的启动钩子（KMC/KUAL 等）。
- 能通过 USB 访问用户分区，并且已备份用户分区、知道如何回到原厂界面。
- 不同越狱方案的钩子位置不同，需要按设备实际情况调整；仓库脚本不修改 rootfs，运行时文件都在 `/mnt/us/` 下。
- 公共发布版本不包含任何 Kindle 原厂专有字体。

## 目录结构

| 路径 | 说明 |
| --- | --- |
| `rust/oasis-launcher` | Oasis 书架、设置、Wi‑Fi 与阅读器启动 |
| `rust/oasis-reader` | Oasis 电子书解析、排版、翻页与阅读界面 |
| `rust/slint-backend-kindle-oasis` | 面向 Oasis 的 Slint framebuffer 后端（上游 MIT/Apache-2.0 派生） |
| `pw3/rust/kindle-launcher` | PW3 书架、设置、Wi‑Fi 与阅读器启动 |
| `pw3/rust/kindle-reader` | PW3 电子书解析、排版、翻页与阅读界面（含 KF8/HUFF/CDIC 支持） |
| `pw3/rust/kindle-send` | PW3 的局域网图书上传小服务 |
| `pw3/rust/slint-backend-kindle-patched` | PW3 使用的 Slint framebuffer 后端（上游 MIT/Apache-2.0 派生） |
| `pw3/scripts/device` | PW3 会话、自动启动与发送服务脚本 |
| `rust/musl-stubs` | ARM musl 链接所需的空 `libdl.a` 归档 |
| `scripts/device` | Oasis 会话管理、自动启动与发送服务脚本 |
| `assets/fonts` | Noto Sans SC Bold 及 OFL 许可文本 |
| `tools/gen_advance` | 从字体生成 BMP 字宽表的主机端小工具 |
| `docs` | 构建、安装与架构说明 |

## 快速开始

| 想了解 | 看这里 |
| --- | --- |
| Oasis 怎么编译 | [docs/BUILD.md](docs/BUILD.md) |
| Oasis 怎么安装与回滚 | [docs/INSTALL.md](docs/INSTALL.md) |
| 代码模块如何划分 | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| PW3 的构建、安装与字体 | [pw3/README.md](pw3/README.md) |

PW3 使用 `.\tools\build-pw3.ps1` 构建；公共发布版本只包含 SIL OFL 1.1 的 Noto Sans SC，不包含任何 Kindle 原厂专有字体。

## 许可证

本项目整体以 **GPL-3.0-only** 发布，见根目录 `LICENSE`。原因是界面工具包 Slint 1.18.0 的免费嵌入式使用路径为 GPL-3.0-only；Slint 的其他许可选项及第三方声明见 [THIRD-PARTY.md](THIRD-PARTY.md)。

两个 vendored Slint 后端（`rust/slint-backend-kindle-oasis` 与 `pw3/rust/slint-backend-kindle-patched`）保留其上游的 MIT / Apache-2.0 双许可文件；`assets/fonts` 中的 Noto Sans SC 使用 SIL OFL 1.1，详见 `assets/fonts/OFL.txt`。
