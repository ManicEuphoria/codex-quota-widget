# 号池额度浮窗

桌面浮窗，显示宁翊号池 Codex key 的本周额度：剩余百分比、重置倒计时和用量节奏。支持 macOS 与 Windows。

## 安装 / 升级

macOS（终端）：

```sh
curl -fsSL https://raw.githubusercontent.com/ManicEuphoria/ny-quota-widget/main/install.sh | sh
```

Windows（PowerShell）：

```powershell
irm https://raw.githubusercontent.com/ManicEuphoria/ny-quota-widget/main/install.ps1 | iex
```

重复执行即升级到最新版。右键浮窗可设置开机启动、始终置顶、固定展开和额度提醒。

## 读取哪个 key

按顺序找 Codex 配置目录：`NYQ_CODEX_HOME`、`CODEX_HOME`、`~/.codex-ningyi`（存在时）、`~/.codex`。从 `config.toml` 当前 `model_provider` 的 `base_url` 得到号池地址，key 取 `auth.json` 的 `OPENAI_API_KEY`，没有时取该 provider `env_key` 指定的环境变量。

## 发版

推送 `v*` 标签，GitHub Actions 会构建两端并发布 Release，安装脚本始终下载最新 Release。
