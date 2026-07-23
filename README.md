# 喵尾巴 MiaoTyper v3.0

喵尾巴是一个低内存占用的 Windows 输入辅助工具。在指定标点键按下时，程序会先插入自定义后缀，再保留原来的标点输入。

示例：`你好。` → `你好喵。`

## 功能

- 自定义触发字符，默认 `.!?`
- 自定义插入后缀，默认 `喵`
- 中英文常见标点使用同一物理键时自动匹配
- 防止按住按键时重复插入后缀
- 支持随时启停、托盘常驻和单实例运行
- 设置保存后立即生效
- 完全本地运行，不记录输入内容

## 使用

1. 从 GitHub Actions 的构建产物下载 `MiaoTyper-windows-x64.zip`。
2. 解压并运行 `MiaoTyper.exe`。
3. 修改触发字符和后缀后点击“保存”。
4. 关闭窗口后程序继续在系统托盘运行，右键托盘图标可启停或退出。

配置文件位于 `%APPDATA%\MiaoTyper\config.ini`。

## GitHub Actions 构建

在仓库的 `Actions` 页面选择 `Build Windows EXE`，点击 `Run workflow`。任务完成后，在页面底部下载 `MiaoTyper-windows-x64` 构建产物。

推送以 `v` 开头的标签时，例如 `v3.0.0`，工作流还会自动创建 GitHub Release 并附加 zip 文件。

## 本地构建

需要 Rust stable 与 MSVC 构建工具：

```powershell
cargo build --release
```

生成文件：`target\release\MiaoTyper.exe`。

## 实现说明

- 使用 Rust 和原生 Win32 API，不依赖 Python、Qt、WebView 或额外运行时。
- 使用 Windows 低级键盘钩子识别物理按键，并用 Unicode 输入事件插入后缀。
- 为避免影响快捷键，按住 Ctrl、Alt 或 Windows 键时不会触发后缀插入。
- 中文输入法最终输出由输入法决定，因此触发匹配基于物理标点键，不支持可靠监听任意汉字。

## 作者

- LPHLM
- QQ：1297839440
- GitHub：https://github.com/LPLHM

本项目使用 AGPL-3.0-only 许可证。
