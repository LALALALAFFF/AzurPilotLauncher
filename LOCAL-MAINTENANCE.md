# 本地维护

核心目录为 AzurPilot，启动器目录为 AzurPilotLauncher。启动器按以下顺序定位核心：
绝对路径环境变量 `AZURPILOT_REPO_DIR`、启动器附近的 `AzurPilot` 目录（便携布局）、
用户数据目录 `~/Library/Application Support/AzurPilot/core`（macOS）。

## 首次安装

全新机器上只放启动器即可。首页显示「安装核心」时点击它，启动器会：
从 `https://github.com/LALALALAFFF/AzurPilot` 的 master 下载核心（优先浅克隆，
没有可用 Git 时下载 zip）、用内嵌 uv 安装 Python 3.14 与 `uv.lock` 依赖、
必要时下载便携 Node.js 构建前端，并尝试安装 Android platform-tools 的 adb。
核心和运行环境全部写入用户数据目录，不受 macOS App Translocation 影响。
首次安装需要联网；完成后启动、运行与回退都不再依赖外部网络。

已有便携核心（启动器旁的 AzurPilot 目录）会继续使用，不会被迁移或覆盖。
更新已有核心或启动器前请先提交或暂存工作区改动，并备份配置与数据库。

## 启动器首页

默认打开首页。直接启动使用本地版本。检查核心更新只获取自己的 master，先比较提交，再点更新并启动。
版本回退只读取本地切换记录，选定提交后点回退并启动。切换仅影响代码，请另行备份配置和数据库。
要在每次启动时显示首页，请关闭自动运行服务，并正常打开启动器。核心运行中需先停止服务。

## 操作

在对应项目根目录运行。更新启动器源码后需另行重新编译。核心也可以在 WebUI 的更新页分别点击获取和更新。
仅 fetch 会访问 GitHub。关闭运行中的程序后再使用命令行切换版本。

- `python3 maintain.py fetch` 从指定的 LALALALAFFF 仓库获取候选提交，不修改工作区。
- `python3 maintain.py apply` 快进到本地候选，保留切换前的提交。
- `python3 maintain.py list` 查看当前提交和本机保存过的版本。
- `python3 maintain.py rollback` 回到上一次切换前的版本，也可以追加列表里的完整提交哈希。

回退使用 detached HEAD，不会改写分支。要继续开发请先新建分支或切回主分支。
回退仅覆盖 Git 跟踪的源码，无法恢复数据库、未跟踪文件或依赖。若上次进程异常退出，
请先确认没有并发维护操作，再检查 Git 目录中的 ap-maintenance.lock。
原有第三方同步和发布流程存放于 .github/disabled，不再自动运行。
