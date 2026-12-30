# 架构

## 进程与模块

- `rust/oasis-launcher`：书架主程序 `kindle-launcher`。负责扫描书籍、封面缓存、Wi‑Fi 管理、亮度/电池/时间显示、设置持久化，以及通过 launch-request 文件把阅读任务交给阅读器。
- `rust/oasis-reader`：阅读器 `kindle-reader`。负责 TXT/MD/EPUB/MOBI/KF8 解析、CSS 子集、分页排版、目录、字体与进度保存，并绘制正文页和休眠封面。
- `rust/slint-backend-kindle-oasis`：修改版 Slint Kindle 后端，包名为 `slint-backend-kindle`。实现 framebuffer 输出、电子墨水刷新、触摸坐标逆旋转、BMA222E 姿态输入、实体翻页键和电源键。上游项目为 MIT/Apache-2.0；本地增加了 Oasis 硬件适配和旋转模式。

## 显示与方向

- framebuffer 固定为 1072×1448 竖屏坐标；横屏（90°/270°）由后端交换窗口尺寸并用 Slint 渲染旋转输出。
- 后端默认只应用 0°/180° 竖持姿态；90°/270° 横屏姿态在设置开启“允许横屏旋转”后才生效。设置写入 `/mnt/us/kindle-oasis/launcher/config/allow-landscape.txt`，书架和阅读器共用。
- 触摸坐标、窗口尺寸、实体翻页键映射都以应用后的方向为准。

## 设备端会话管理

- `scripts/device/oasis-emergency.sh` 是 KMC `framework_ready` 钩子入口，负责启动 `autostart-runner.sh`。
- `scripts/device/autostart-runner.sh` 检查启用标记与 `skip-next-boot`，再启动 `oasis-session`。
- `scripts/device/oasis-session.sh` 在 Rust 界面与串口的原厂显示/音量服务之间切换；退出码 46 用于 USB 传输交接，退出码 44/0 用于重启或回原厂。
- 所有运行时配置和日志都在用户分区 `/mnt/us/kindle-oasis` 下，不修改 rootfs。

## 字体

- 默认阅读与 UI 字体：`assets/fonts/NotoSansSC-Bold.ttf`（SIL OFL 1.1）。
- 阅读器使用 `tools/gen_advance` 预生成的 256px BMP 字宽表 `rust/oasis-reader/assets/noto_advance_u16.bin` 进行分页测量。
- `fangsong` 等外部阅读字体从 `/mnt/us/kindle-oasis/fonts/reader-<key>.ttf` 与其 `.adv` 表懒加载；这些外部字体不随仓库分发。
