# 喵尾巴 MiaoTyperust

基于Rust的重构版本

喵尾巴是一个低内存占用(Win测试约 7MB)的 Windows / Linux 输入辅助工具。在指定标点键按下时，程序会先插入自定义后缀，再保留原来的标点输入。

示例：`你好。` → `你好喵。`

## 功能

- 自定义触发字符，默认 `.!?`
- 自定义插入后缀，默认 `喵`
- 中英文常见标点使用同一物理键时自动匹配
- 防止按住按键时重复插入后缀
- 支持随时启停、托盘常驻和单实例运行
- 支持按进程名或完整路径排除指定程序
- 可选在按回车时自动补充句末后缀
- 设置保存后立即生效
- 完全本地运行，不记录输入内容

## 使用

1. Windows 下载 `MiaoTyper-windows-x64.zip`，Linux 下载 `MiaoTyper-linux-amd64.deb`。
2. Windows 解压并运行 `MiaoTyper.exe`；Debian/Ubuntu 使用 `sudo apt install ./MiaoTyper-linux-amd64.deb` 安装。
3. 修改触发字符、后缀和其他选项后点击“保存”。
4. 关闭窗口后程序继续在系统托盘运行，右键托盘图标可启停或退出。

排除程序使用分号、逗号或竖线分隔，例如：`Code.exe; notepad.exe`。只填写文件名时匹配任意目录中的同名进程；填写完整路径时仅匹配该路径，匹配不区分大小写。

启用“回车时自动在句末补后缀”后：

- `你好` 后按回车，结果为 `你好喵` 后换行。
- `你好。` 后按回车，结果为 `你好喵。` 后换行。
- 如果标点已经触发过自动后缀，不会在回车时重复添加。
- Shift+Enter、Ctrl+Enter、Alt+Enter 和 Windows 组合键保持原行为。

配置文件位于 `%APPDATA%\MiaoTyper\config.ini`。

## GitHub Actions 构建

在仓库的 `Actions` 页面选择 `Build Windows EXE and Linux DEB`，点击 `Run workflow`。Windows 与 Linux 任务会并行执行，完成后可下载 `MiaoTyper-windows-x64` 和 `MiaoTyper-linux-amd64` 两份构建产物。

推送以 `v` 开头的标签时，例如 `v3.1.0`，工作流还会自动创建 GitHub Release，并附加 Windows ZIP 与 Linux DEB。

## Linux

Linux 版本使用 GTK4 界面和 evdev/uinput 输入后端，同时适用于 X11 与 Wayland。安装后需要将当前用户加入 `input` 组并重新登录：

```bash
sudo usermod -aG input "$USER"
```

该权限允许应用读取键盘设备和创建虚拟键盘。程序只在内存中处理按键，不记录输入内容。Linux 后端目前有以下限制：

- Wayland 没有统一的前台进程查询接口，因此 Linux 版暂不支持“排除程序”。
- Unicode 后缀使用 Linux 桌面常见的 `Ctrl+Shift+U` 输入序列，部分游戏、终端原始模式或自定义输入框可能不支持。
- 当前使用第一个检测到的物理键盘，多键盘和设备热插拔需要重新启动程序。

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
- 回车句末判断使用当前窗口的物理按键状态，不读取或记录文本；粘贴整段内容后立即回车时，无法可靠判断粘贴文本末尾是否有标点。

## 原作者

- LPHLM
- GitHub：https://github.com/LPLHM

本项目使用 AGPL-3.0-only 许可证。
