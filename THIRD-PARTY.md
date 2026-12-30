# 第三方组件与许可

本项目整体以 GPL-3.0-only 发布，根目录 `LICENSE` 为完整许可文本。

## Slint 1.18.0

- Cargo 元数据中的许可表达式：`GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`
- 本项目使用其中的 `GPL-3.0-only` 路径；Slint 的许可原文保存在 `third_party/slint/`。
- 上游项目：<https://github.com/slint-ui/slint>

## slint-backend-kindle（vendored）

- 位置：`rust/slint-backend-kindle-oasis`、`pw3/rust/slint-backend-kindle-patched`
- 许可：MIT OR Apache-2.0（保留原始 `LICENSE-MIT`、`LICENSE-APACHE` 与 `README.md`）
- 上游项目：<https://github.com/sverrejb/slint-kindle-backend>
- 本地修改包括 Oasis 的 framebuffer/触摸/实体键/重力感应适配与可选横屏旋转，以及 PW3 的 framebuffer/触摸/电源与刷新适配。

## Noto Sans SC Bold

- 文件：`assets/fonts/NotoSansSC-Bold.ttf`
- 版权：Copyright © 2014-2021 Adobe (<http://www.adobe.com/>), with Reserved Font Name 'Source'.
- 许可：SIL Open Font License 1.1；完整文本见 `assets/fonts/OFL.txt`
- `rust/oasis-reader/assets/noto_advance_u16.bin` 与 `pw3/rust/kindle-reader/assets/noto_advance_u16.bin` 是由该字体通过 fontdue 0.9.5 生成的 BMP 字宽表，随字体按同一许可分发。

## Rust Crates

其余第三方 crate 的版本固定在 `rust/*/Cargo.lock`、`pw3/rust/*/Cargo.lock` 与 `tools/gen_advance/Cargo.lock` 中；各 crate 的版权与许可信息以 crates.io 源包中的 `Cargo.toml` / `LICENSE*` 为准。分发二进制时请一并保留这些上游许可声明。
