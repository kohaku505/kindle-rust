# 设备端安装与回滚

## 前置条件

- 已越狱的 Kindle Oasis 1（Wi‑Fi）。当前脚本按以下真机环境编写：固件 `5.16.2.1.1`，具备 KMC（在 `framework_ready` 执行 `/mnt/us/emergency.sh`）与 KUAL/PEKI。
- 能通过 USB 访问用户分区（挂载为可移动磁盘）。
- 已备份用户分区；了解如何退出或移除自动启动。

不同越狱方案的启动钩子不同。若设备没有在 `framework_ready` 执行 `/mnt/us/emergency.sh` 的机制，需要自行把 `scripts/device/autostart-runner.sh` 接到对应启动点。

## 部署文件

从构建产物准备：

```text
target/launcher/armv7-unknown-linux-musleabihf/release/kindle-launcher
  -> /mnt/us/kindle-oasis/bin/oasis-launcher
target/reader/armv7-unknown-linux-musleabihf/release/kindle-reader
  -> /mnt/us/kindle-oasis/bin/oasis-reader
```

从 `scripts/device` 复制：

```text
oasis-session.sh       -> /mnt/us/kindle-oasis/bin/oasis-session
autostart-runner.sh    -> /mnt/us/kindle-oasis/bin/autostart-runner.sh
autostart-enable.sh    -> /mnt/us/kindle-oasis/bin/autostart-enable.sh
autostart-disable.sh   -> /mnt/us/kindle-oasis/bin/autostart-disable.sh
oasis-emergency.sh     -> /mnt/us/emergency.sh
```

并给这些脚本和两个二进制度可执行权限（例如 `chmod 755`）。脚本会自行创建 `/mnt/us/kindle-oasis` 下的 `config`、`data`、`reports` 等目录。

## 启用自动启动

在设备用户分区创建启用标记：

```sh
mkdir -p /mnt/us/kindle-oasis/config
printf 'enabled\n' > /mnt/us/kindle-oasis/config/autostart.enabled
```

或在设备 shell 中运行 `autostart-enable.sh`。随后安全弹出 USB 并重启。启动后 KMC 应执行 `/mnt/us/emergency.sh`，由 `autostart-runner.sh` 启动 `oasis-session`，再进入 Rust 书架。

日志位于 `/mnt/us/kindle-oasis/reports/oasis-session.log` 与 `autostart.log`。

## 临时回到原厂界面

- 若要本次启动跳过 Rust 界面：创建 `/mnt/us/kindle-oasis/config/skip-next-boot`，下一次启动 runner 会消费该标记并留在原厂 UI。
- 要长期停用：删除 `/mnt/us/kindle-oasis/config/autostart.enabled`，或直接移除 `/mnt/us/emergency.sh`，然后重启。
- 项目内脚本在退出独占会话时会尝试暂停/恢复原厂 `pillow`、`awesome`、`volumd` 显示与音量服务；异常退出时先通过 USB 删除自动启动标记并重启。

## 回滚

USB 连接设备后，把之前备份的 `oasis-launcher` / `oasis-reader` 复制回 `/mnt/us/kindle-oasis/bin/`，删除 `/mnt/us/emergency.sh` 和 `/mnt/us/kindle-oasis/config/autostart.enabled`，再重启即可回到原厂界面。
