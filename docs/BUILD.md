# 构建（Oasis）

> 本文说明如何从源码交叉编译 **Kindle Oasis 1（Wi‑Fi）** 的两个二进制。PW3 目标的构建见 [pw3/README.md](../pw3/README.md)。

## 前置条件

- Rust 稳定版工具链（当前验证版本：rustc 1.99.1）。
- ARMv7 musl 目标：

```text
rustup target add armv7-unknown-linux-musleabihf
```

- Cargo 依赖：首次构建需要能访问 crates.io，或提前准备好离线缓存。
- 宿主机提供 `rust-lld`（rustup 安装的工具链默认自带）。

## 一键构建（Windows PowerShell）

在仓库根目录运行：

```powershell
.\tools\build.ps1
```

可用参数：

| 参数 | 作用 |
| --- | --- |
| `-Offline` | 使用 Cargo 离线缓存 |
| `-TargetRoot <路径>` | 指定构建缓存根目录。仓库路径含中文、空格并导致 MinGW 链接器报找不到临时对象文件时，改到纯 ASCII 路径，如 `D:\kindle-oasis-build` |
| `-Crate launcher` / `-Crate reader` | 只构建单个目标 |

示例：

```powershell
.\tools\build.ps1 -Offline
.\tools\build.ps1 -Offline -TargetRoot D:\kindle-oasis-build
.\tools\build.ps1 -Crate launcher
.\tools\build.ps1 -Crate reader
```

脚本会自动做三件事：

1. 从 `rustc --print sysroot` 找到当前工具链的 `rust-lld` 并设置 ARMv7 linker；
2. 设置 `RUST_FONTCONFIG_DLOPEN=1`；
3. 把 `rust/musl-stubs` 加入 `RUSTFLAGS`，为 `fontconfig-dlopen` 提供空的 `libdl.a`。

## 构建产物

| 目标 | 产物路径 |
| --- | --- |
| 书架 | `target/launcher/armv7-unknown-linux-musleabihf/release/kindle-launcher` |
| 阅读器 | `target/reader/armv7-unknown-linux-musleabihf/release/kindle-reader` |

如果使用了 `-TargetRoot`，把上面的 `target` 替换成该路径；Linux/macOS 可用环境变量 `TARGET_ROOT` 指定同样的缓存根目录。部署到设备时分别改名为 `oasis-launcher` 和 `oasis-reader`，步骤见 [INSTALL.md](INSTALL.md)。

## 手动构建（Linux / macOS）

```sh
SYSROOT="$(rustc --print sysroot)"
HOST="$(rustc -vV | sed -n 's/^host: //p')"
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER="$SYSROOT/lib/rustlib/$HOST/bin/rust-lld"
export RUST_FONTCONFIG_DLOPEN=1
export RUSTFLAGS="-L native=$PWD/rust/musl-stubs"

CARGO_TARGET_DIR="$PWD/target/launcher" cargo build --release --target armv7-unknown-linux-musleabihf --manifest-path rust/oasis-launcher/Cargo.toml
CARGO_TARGET_DIR="$PWD/target/reader" cargo build --release --target armv7-unknown-linux-musleabihf --manifest-path rust/oasis-reader/Cargo.toml
```

部分发行版的 `rust-lld` 可能不在上述目录，可用 `find "$SYSROOT" -name rust-lld -type f` 找到实际文件后设置给环境变量。也可使用 `tools/build.sh`。

## 重建 Noto 字宽表

阅读器的默认字宽表 `rust/oasis-reader/assets/noto_advance_u16.bin` 是从 `assets/fonts/NotoSansSC-Bold.ttf` 按 fontdue 0.9.5 的 `metrics(ch, 256.0)` 四舍五入生成的 65536 个 little-endian `u16`（共 131072 字节）：

```sh
cd tools/gen_advance
cargo run --release -- ../../assets/fonts/NotoSansSC-Bold.ttf ../../rust/oasis-reader/assets/noto_advance_u16.bin
```

只有更换默认字库或升级 fontdue 时才需要重新生成。

## 相关文档

- [架构说明](ARCHITECTURE.md)：模块划分、显示方向与设备端会话管理。
- [安装与回滚](INSTALL.md)：把二进制和脚本部署到设备。
- [pw3/README.md](../pw3/README.md)：PW3 目标的构建与安装。
- [根 README](../README.md)：项目概览与支持机型。
