# 原程序逆向解析：组件拓扑、界面布局与功能逻辑

分析对象：`原始便捷包/SecureCRT SecureFX_9.6.3_x64_绿色汉化版-20250613.zip`（版本 9.6.3.3599）。
方法：只读静态分析——PE 资源解析（pefile）、CHM 帮助解包（hh.exe -decompile）并解析目录树、
菜单/键映射/脚本样例文本分析；不执行许可相关组件，不复制其二进制、字体、图标、菜单和商标资源。
解包与解析产物保存在被 Git 忽略的 `原始便捷包/_analysis/` 目录，不进入产品与发布包。

## 1. 组件拓扑（134 个顶层条目）

| 类别 | 组件 | 说明 |
| --- | --- | --- |
| 主程序 | `SecureCRT.exe` (5.5 MB)、`SecureFX.exe` (442 KB) | CRT 主程序资源含 ACCELERATOR/DIALOG(27)/MENU(10)/STRING(214)/TOOLBAR/TYPELIB/PNG/ICON；FX 主程序仅图标/版本，界面在 TransferUI |
| 界面模块 | `ClientConfigUI96U.dll` (87 对话框)、`TransferUI96U.dll` (43)、`CommonUI96U.dll` (18)、`ConnectDialog96U.dll` (12) | 全局/会话选项、传输窗口与同步/计划任务、公共对话框（关于/许可/创建证书）、连接与新建会话向导 |
| 协议模块 | `SSH2.dll`、`SSH2Core96U.dll`、`SSH2Client96U.dll`、`Telnet.dll`、`TelnetSsl.dll`、`Rlogin.dll`、`Serial.dll`、`Tapi.dll`、`Raw.dll`、`Local.dll`、`RDP.dll`、`SFTP.dll`、`SCP.dll`、`FTP.dll`、`FTPSSL.dll`、`HTTP.dll`、`HTTPS.dll`、`TLSCore96U.dll` | 连接与文件传输协议全集；各协议 DLL 携带自己的会话配置对话框与字符串 |
| 脚本 | `vpython27.zip/.dll`、`Python2/310/311/312/313-shim.dll`、`Scripts/*.py`、`*.vbs` (28 个)、`Scripts/VRALib` | Python 与 VBScript/ActiveX 自动化；CHM 记录脚本对象参考 |
| 键映射 | `Keymaps/`: CRiSP、doorway、tn3270、VShell、vt100、vt220、vt220-linux、vt400、wyse50 | 终端键盘仿真配置 |
| 菜单/按钮栏 | `Menus/`: default、allsystem、example、Japanese、kiosk (.mnu) + 图标 | 加速键表 + 命令字符串表（default.mnu 含 13 个加速键、30 条命令） |
| CLI 工具 | `vsftp.exe`、`vsh.exe`、`sfxcl.exe`、`vcp.exe`、`vpka.exe`、`vslsreg.exe` | 命令行 SFTP/远程执行/批量传输/复制 |
| 文档 | `SecureCRT.chm` (510 主题)、`SecureFX.chm` (171 主题)、README/HISTORY/EULA | 全量功能说明与脚本参考 |
| 其他 | VT100 字体 (.FON×4)、`SSH1.enable`、语言/界面资源 | 终端位图字体、SSH1 可选开关 |
| 排除（不使用） | `Activator.exe`、`vkeygen.exe`、`LicenseHelper.exe`、绿化/清理脚本、注册表文件、许可视频 | 许可绕过与安装辅助，明确不执行、不复刻 |

## 2. 主窗口布局与菜单结构

原程序为经典多文档界面（MDI/多标签）：顶部菜单栏、工具栏/按钮栏、会话管理器侧栏、标签/平铺工作区、命令窗口（底部预输入栏）、命令管理器、活动会话管理器、暂存器（Scratchpad）、状态栏与可配置关键字高亮。

- **SecureCRT 菜单栏**（来自 CHM “Menus” 与 `default.mnu`）：系统菜单、文件、编辑、查看、选项、传输、脚本、工具、窗口、帮助。
- **SecureFX 菜单栏**：系统、文件、编辑、查看、选项、工具、窗口、帮助。
- **default.mnu 加速键**：Connect(Alt+C)、Connect in Tab/Tile(Alt+B)、Connect Local Shell(Alt+Shift+L)、Open Scratchpad(Alt+Shift+S)、New SFTP Tab(Alt+P)、Quick(Alt+Q)、Go to Command Window(Alt+G)、Go to Session Manager(Alt+M)、Go to Command Manager(Alt+J)、Go to Active Sessions(Alt+Z)、Zoom in/out/reset(Ctrl+0xBB/0xBD/0)。
- **default.mnu 命令字符串表**（30 条）：Clone Session、Connect、Connect Local Shell、Connect in Tab/Tile、Go to Active Sessions、Go to Command Manager、Go to Command Window、Go to Session Manager、Lock Session、New SFTP Tab、Open File、Open Scratchpad、Quick、Session Manager、Zoom in/out/reset 等。
- **CHM 主窗口主题**：Getting to Know the Window、Working with the Window、Customizing Session Behavior、Logging a Session、Command-Line Options、Setting Web Browser Associations、Xmodem/Zmodem 传输、Passphrase Protecting Data、Administrative Template、FIPS Mode。

## 3. 对话框与选项逻辑（资源解析 + CHM 对照）

解析到的对话框标题（完整列表见 `original-dialogs.md`）体现出会话/全局配置的全部逻辑面：

- **连接与会话**：连接、快速连接、新建会话向导（各协议模块均有自己的向导页）、复制会话、查找会话、请输入主机名、保存会话、快捷方式名称、程序数据文件夹、应用默认会话修改、锁定/解锁会话（所选/全部）、多行粘贴确认、粘贴为引用。
- **终端与外观**（ClientConfigUI）：选项、终端仿真设置、ANSI 颜色、配色方案/新建配色方案/新建颜色调色板、关键字高亮/关键字列表属性/编辑关键字、状态栏、高级、映射选定按键/映射按键、编辑文件类型、个人数据位置/文件夹、配置路径、导出设置。
- **键盘/按钮/命令窗口**（SecureCRT.exe）：按键映射编辑器、映射按钮、按钮管理、按钮栏管理、新建按钮栏、重命名按钮栏、对话框、便签编辑器属性、命令窗口属性、锁定会话。
- **认证与安全**：防火墙属性（用户名/密码提示）、凭据属性、管理已保存的凭据、创建密码/输入密码/修改或重置密码、创建证书、证书验证、SSH2 监控服务器属性、请输入 RDP 密码、Python 签名验证错误。
- **日志/预期发送/打印/传输**：日志文件、预期/发送属性、页面设置、直通打印属性、Zmodem 传输、Xmodem 传输、TFTP 本地目录、TFTP 服务器。
- **SecureFX 传输界面**（TransferUI）：同步、同步会话属性、快速同步、手动下载/手动上传、恢复传输、删除队列项、确认替换文件、确认上传、选择传输类型、选择目标、切换目录、创建文件夹、删除、引用命令、任务属性、计划任务管理器、管理书签/复制书签、打开 URL、打开方式、打开远程文件（未知类型提示）、确认使用缓存文件、替代用户登录、请输入用户名/密码/账户名/代理用户名/代理密码/响应、目录树检测失败。

## 4. 终端仿真、键盘与显示逻辑

CHM “Terminal Emulation Settings / Customizing the Terminal Screen / Configuring the Keyboard / Printing” 主题清单：
- Changing the Terminal Emulation Type
- Changing Terminal Emulation Modes
- Enabling Emacs Compatibility
- ANSI Color Settings
- Advanced Terminal Settings
- Escape Sequences
- Creating a Personal Font Map
- Changing the Terminal Font
- Changing the Properties of the Text Cursor
- Changing Foreground and Background Colors
- Changing the Size of the Terminal Screen
- Setting the Keyboard Emulation
- Overview of Keymaps
- Customizing a Keymap
- Modifying the Behavior of Backspace and Delete
- Table of Keymap Functions
- Default TN3270 Keymappings
- ASCII Control Codes
- Send String and Function Key Commands
- Emulation-Specific Keymappings
- Determine Escape Sequence Key Codes
- Printing Functions
- Customizing Basic Print Settings

键映射文件 9 种：CRiSP、doorway、tn3270、VShell、vt100、vt220、vt220-linux、vt400、wyse50；终端位图字体 VT100/DB/DT/W。

## 5. 安全连接、脚本与文件传输逻辑

- **Secure Connections**：Security Considerations, Port Forwarding with SSH, Configuring Port-Forwarding Filters, Public-Key Authentication for SSH1, Public-Key Authentication for SSH2, Changing the Passphrase for a Private Key, Key Terminology, Managing Host Keys, Using X.509 Certificates, Using the Agent
- **Using the Software**：Getting to Know the Window, Working with the Window, Customizing Session Behavior, Logging a Session, Command-Line Options, Setting Web Browser Associations, Transferring Files with Xmodem, Transferring Files with Zmodem, Passphrase Protecting Data, Administrative Template, FIPS Mode
- **Scripting**：Creating ActiveX Scripts, Creating Python Scripts, Handling Script Errors, Overview of Script Objects, Determining Escape Sequence Key Codes, SendKeys Keystroke Table, Script Objects Reference, Example Scripts
- **脚本对象参考**：SecureCRT 共 283 个对象、71 个方法、180 个属性，覆盖 Application/Arguments/Clipboard/CommandWindow/Connection/Session/Screen/Terminal/Agent/AccessControlEntry/FileSystem 等（完整对象清单见 `original-dialogs.md`）。
- **SecureFX 使用逻辑**：Getting to Know the Window, Passphrase Protecting Sensitive Configuration Data, Remote File Editing, Administrative Template, FIPS Mode, How To...；目录同步、任务计划、书签、远程文件编辑、手动上下载、引用命令、替换确认等。

## 6. 与 ai-crt 当前实现的映射（差距）

| 原程序能力域 | 原程序逻辑要点 | ai-crt 现状 | 下一步 |
| --- | --- | --- | --- |
| 菜单栏/工具栏/按钮栏 | 10 个菜单、加速键与命令表、按钮栏管理器、命令窗口/命令管理器/活动会话/暂存器 | 浏览器界面为单页布局（连接表单 + 终端 + SFTP 面板），无按钮栏/命令窗口/命令管理器/暂存器 | 增加菜单式工作区：会话管理器树、标签/平铺、命令窗口（批量发送）、命令管理器、暂存器、可配置按钮栏 |
| 会话选项 | 87 个配置对话框覆盖终端/仿真/颜色/关键字/键映射/日志/预期发送/防火墙/打印 | 会话字段：host/port/user/auth/terminal/policy/fingerprint；`config.json` 管 web 开关与端口 | 扩展 profiles schema：仿真类型/颜色方案/字体/键映射/日志/登录脚本/端口转发/代理 |
| 终端仿真 | VT100/220/320/400、Wyse、TN3270、SCO、ANSI，键映射与字体映射 | VT/ANSI 状态机 + xterm.js 渲染 + TERM 预设 | 仿真预设与模式切换、键映射编辑器/导入、字体与颜色方案 |
| 协议 | SSH2/SSH1、Telnet/SSL、Rlogin、Serial、TAPI、Raw、Local、RDP、SFTP/SCP、FTP/FTPSSL、HTTP/HTTPS | SSH2、Telnet、RDP(ironrdp-agent)、SFTP、SCP、FTP、Local PTY | Telnet/SSL、Serial、Rlogin、Raw、HTTP/HTTPS、FTPS、SSH1(隔离) |
| 转发/代理 | 本地/远程/动态转发、转发过滤器、防火墙/代理、X.509、Agent、GSSAPI | 本地/远程/动态 SOCKS5、ProxyJump；SSH agent 未接 | 转发过滤器、HTTP/SOCKS 代理链、agent/X.509、GSSAPI |
| 明文/密钥/证书管理 | 凭据管理、创建证书、公钥助手、密码保护 | 已知主机存储、私钥文件认证 | 凭据库（OS keychain）、证书/公钥助手 |
| 脚本 | Python/VBScript + 283 个对象 API | 无 | Rust/Lua/WASM 沙箱脚本运行时 + CLI 自动化 |
| 会话日志与打印 | 日志文件、直通打印、页面设置、Zmodem/Xmodem、TFTP | SSH 原始会话日志（--log-dir） | 时间戳/脱敏/轮转、回放、Telnet 日志、打印、Zmodem |
| SecureFX 传输 | 队列/恢复、同步与快速同步、计划任务、书签、文件类型、远程编辑、替换确认、双窗格 | 双窗格 SFTP 浏览/上传下载/传输进度；`ai-crt sync` 单向同步；`ai-crt ftp` | 传输队列（暂停/恢复/重试）、双向同步、计划任务、书签、远程编辑、文件类型关联 |
| 命令行工具 | vsftp / vsh / sfxcl / vcp | `ai-crt sftp/scp/ftp/sync/forward/shell/rdp` | 批量脚本 CLI、任务文件、退出码约定 |

> 说明：原程序对话框的控件级布局（控件类型/文本/坐标）解析器仍在完善（VanDyke 扩展对话框模板使用 20 字节项头与 DWORD 扩展计数），已确认的对话框标题与代理模块清单见 `original-dialogs.md`；后续将据此逐项对齐界面排版。

## 7. 细节补充文档（控件级布局与菜单命令全表）

- `original-dialog-layouts.md`：158 个对话框的控件级布局（类名/文本/控件 ID/位置尺寸 DLU），例：SecureCRT「页面设置」215×97 DLU（左/右/上/下边距 Static+Edit 1102–1105、打印机字体按钮）、「加载配置文件」186×95 DLU（ListBox 1027 112×81、确定/取消按钮）、「Zmodem 传输」、「新建会话向导」（静态说明文本、协议下拉框、向导按钮）等；SecureCRT 脚本 API 对象（283 个对象、71 方法、180 属性）见 `original-dialogs.md`。
- `original-menus-commands.md`：各模块 RT_MENU 解析出的真实菜单树与 `default.mnu` 加速键/命令表。已确认的菜单结构示例：
  - 文件(&F)：连接(&C)... Alt+C、快速连接(&Q)... Alt+Q、在标签/平铺窗口中连接(&B)... Alt+B、连接本地终端(&E) Alt+Shift+L…
  - 编辑弹出菜单（Popup）：复制(&C)、粘贴(&P)、复制并粘贴、粘贴为引用(&Q)
  - 会话弹出菜单（PopupSession）：连接终端(&L) Ctrl+Alt+T、在新窗口中连接(&W) Ctrl+Alt+W、在新标签组中连接(&G) Ctrl+Alt+G、连接文件传输(&O) Alt+X、同时连接两者(&B)
  - 命令弹出菜单（PopupCommand）：发送命令(&S) Enter、送命令到 ▶ 所有会话(&A) Shift+Enter / 所选标签组(&G) / 可见会话(&V)
  - SecureFX 文件(&F) ▶ 新建(&W) ▶ 文件夹(&F)... Ctrl+Shift+N；文件夹弹出菜单：打开(&O) / 下载(&L) / 上传(&A)
  - 添加其他 ▶ 本地 shell(&L) / 便签(&S)
