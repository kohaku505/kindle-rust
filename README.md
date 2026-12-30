# Kindle Rust Bookshelf

非官方的 Kindle 实验性开源项目：用 Rust 和 Slint 在越狱设备上提供电子墨水书架与阅读器，直接使用 framebuffer 渲染，不依赖原厂 Java UI。当前包含 **Kindle Oasis 1（Wi‑Fi）** 和 **Kindle Paperwhite 3** 两个独立目标。

> 这是社区实验项目，与 Amazon、Slint 等没有关联或官方支持。运行需要越狱环境，并应先在可恢复的设备上备份和验证。两个目标均在固件 `5.16.2.1.1` 上开发和验证。

## 功能

- 独立书架：网格/列表视图、封面缓存、最近阅读记录、按屏幕方向自适应的排版。
- 阅读器：TXT、MD、EPUB、MOBI、KF8，含目录、排版设置、进度保存与休眠封面。
- 电子墨水设备后端：framebuffer 刷新控制、触摸、实体翻页键、电源键、亮度、电池、Wi‑Fi 与休眠。
- 旋转：默认只跟随竖屏正向/倒向（0°/180°）；可在设置中开启横屏旋转（90°/270°）。
- 默认阅读字库为采用 SIL OFL 1.1 的 Noto Sans SC；也可从设备用户分区加载自己的外部字体。

## 目录结构

| 路径 | 说明 |
| --- | --- |
| `rust/oasis-launcher` | 书架、设置、Wi‑Fi 与阅读器启动 |
| `rust/oasis-reader` | 电子书解析、排版、翻页与阅读界面 |
| `rust/slint-backend-kindle-oasis` | 面向 Oasis 的 Slint framebuffer 后端（上游 MIT/Apache-2.0 派生） |
| `pw3/rust/kindle-launcher` | PW3 书架、设置、Wi‑Fi 与阅读器启动 |
| `pw3/rust/kindle-reader` | PW3 电子书解析、排版、翻页与阅读界面（含 KF8/HUFF/CDIC 支持） |
| `pw3/rust/kindle-send` | PW3 的局域网图书上传小服务 |
| `pw3/rust/slint-backend-kindle-patched` | PW3 使用的 Slint framebuffer 后端（上游 MIT/Apache-2.0 派生） |
| `pw3/scripts/device` | PW3 会话、自动启动与发送服务脚本 |
| `rust/musl-stubs` | ARM musl 链接所需的空 `libdl.a` 归档 |
| `scripts/device` | 设备端会话管理与自动启动脚本 |
| `assets/fonts` | Noto Sans SC Bold 及 OFL 许可文本 |
| `tools/gen_advance` | 从字体生成 BMP 字宽表的主机端小工具 |
| `docs` | 构建、安装与架构说明 |

## 快速开始

Oasis 的构建说明见 [docs/BUILD.md](docs/BUILD.md)，设备端安装与回滚见 [docs/INSTALL.md](docs/INSTALL.md)，模块划分见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

PW3 的构建、安装与字体说明见 [pw3/README.md](pw3/README.md)。PW3 使用 `.\tools\build-pw3.ps1` 构建；公共发布版本只包含 SIL OFL 1.1 的 Noto Sans SC，不包含任何 Kindle 原厂专有字体。

## 许可证

本项目整体以 **GPL-3.0-only** 发布，见根目录 `LICENSE`。原因是界面工具包 Slint 1.18.0 的免费嵌入式使用路径为 GPL-3.0-only；Slint 的其他许可选项及第三方声明见 [THIRD-PARTY.md](THIRD-PARTY.md)。

两个 vendored Slint 后端（`rust/slint-backend-kindle-oasis` 与 `pw3/rust/slint-backend-kindle-patched`）保留其上游的 MIT / Apache-2.0 双许可文件；`assets/fonts` 中的 Noto Sans SC 使用 SIL OFL 1.1，详见 `assets/fonts/OFL.txt`。
