# ai-crt 干净室功能对标矩阵

## 来源与边界

- 参考材料：`原始便捷包/SecureCRT SecureFX_9.6.3_x64_绿色汉化版-20250613.zip` 内的只读说明与历史文本。
- 参考材料仅用于归纳公开的用户可见能力，不用于复制实现细节、资源、文案、界面或专有格式。
- 未执行 `Activator.exe`、`vkeygen.exe`、`LicenseHelper.exe` 或任何参考可执行文件。
- 本矩阵是需求基线，不代表已经完成对标；每一项都必须由独立实现、互操作测试和行为测试证明。
- “完整复刻”限定为合法、公开标准可实现的功能兼容，不包含许可绕过、DRM 规避、商标冒用或专有二进制兼容。

### 优先级

| 标记 | 含义 |
| --- | --- |
| P0 | MVP 必须完成，否则无法形成可用的远程终端或文件传输产品 |
| P1 | 企业级完整对标项 |
| P2 | 高级、平台特定或生态扩展项 |
| Gated | 受平台限制、安全政策、第三方认证或法律边界约束，需单独评审 |

### 明确排除

| 排除项 | 原因 |
| --- | --- |
| 复制或使用 SecureCRT、SecureFX、VanDyke 名称、商标、图标、字体和界面素材 | 独立品牌与知识产权边界 |
| 激活码生成、许可验证绕过、补丁、注册表注入 | 不实施许可或 DRM 绕过 |
| 复用参考软件的 DLL、EXE、脚本宿主、协议扩展或私有资源 | 干净室独立实现 |
| 声称像素级 UI、私有配置文件或 COM/Script API 二进制兼容 | 需要单独的法律与互操作评审，默认不承诺 |
| 把 FIPS 140-2/140-3 作为产品口头声明 | 认证属于算法模块与产品合规流程，必须以证书和测试报告为准 |

## 终端与网络协议

| 能力域 | ai-crt 目标能力 | 优先级 | 验收证据 |
| --- | --- | --- | --- |
| SSH2 基础 | 密码、公钥、keyboard-interactive（口令自动应答回退）认证已实现；算法协商与安全重协商由 russh 提供 | P0 | 与 OpenSSH 服务端多版本互操作测试 |
| SSH2 密钥 | Ed25519、ECDSA、RSA；OpenSSH 公钥/私钥与证书 | P0 | 生成、导入、认证、撤销与错误密钥拒绝用例 |
| 现代密码套件 | ChaCha20-Poly1305、AES-GCM、AES-CTR/CBC；安全默认与显式禁用旧算法 | P0 | 弱算法策略测试和抓包算法清单 |
| MAC/KEX | SHA-2、UMAC 等标准组合；优先现代 KEX | P1 | OpenSSH `-Q` 支持列表交叉测试 |
| SSH 转发 | local/remote TCP 转发、dynamic SOCKS5 代理与 ProxyJump 跳板链已实现（`ai-crt forward --local/--dynamic/--remote`、`--jump`，均已对 WSL 节点端到端实测）；HTTP/SOCKS 代理、X11 与 agent forwarding 待实现 | P1 | 端口转发端到端和数据面审计 |
| 跳板与代理 | ProxyJump、堡垒机链、HTTP/SOCKS 代理、本地代理命令 | P1 | 多跳链路、认证失败和断线恢复测试 |
| 已知主机 | TOFU、host key 固定、配置导入、证书信任策略 | P0 | 主机密钥变更告警和阻断测试 |
| 密钥代理 | 内置 agent，显式添加、列出、移除密钥 | P1 | 权限隔离和进程退出清理测试 |
| SSH1 | 仅在单独合规评审通过后提供旧系统隔离模式，默认禁用 | Gated | 安全评审与专用兼容环境测试 |
| Telnet | RFC 854 基础、NAWS、LFLOW、日志与安全警告 | P1 | 模拟设备与真实网络设备测试 |
| Telnet/TLS | TLS 参数、证书校验、SNI 和旧设备兼容策略 | P1 | TLS 互操作与拒绝明文降级测试 |
| RLogin | 仅作为遗留协议隔离实现，默认禁用 | P2 | 专用实验环境验证 |
| 串口 | Windows/Linux/macOS 串口、波特率、校验位、流控 | P1 | 虚拟串口回环测试 |
| 移动串口 | Android USB OTG/USB CDC；其他移动平台通过网关或受支持外设 | P2 | 实机设备矩阵和权限测试 |
| 本地 Shell | `ai-crt shell [--command <cmd>] [--cols N --rows N]` 已实现（portable-pty：Windows ConPTY / Unix PTY，stdin/stdout 透传，退出码透传，已实测 echo 与 exit 3）；交互式窗口内尺寸自动同步与信号转发待完善 | P1 | Windows ConPTY 与 Unix PTY 测试 |
| RDP | 通过随包分发的 Apache-2.0 `ironrdp-agent 0.2.0` 引擎提供独立 RDP 会话（`ai-crt rdp connect/status/screenshot/clipboard/…`），含剪贴板文本、RDPDR 下载目录与剪贴板文件传输 | P1（已实现并实测） | 2027-01-01 本机 Windows RDP 实测：连接 0.86s、输入到帧 133–170ms、双向文本剪贴板、RDPDR 下载与剪贴板文件传输 SHA-256 校验通过（见 `docs/verification/rdp-localhost-2027-01-01.md`） |
| 自动登录 | 登录脚本、提示匹配、延迟、重试上限与敏感信息脱敏 | P1 | 确定性交互状态机测试 |
| 连接恢复 | 心跳、超时、重连退避、网络切换恢复 | P1 | 断网/恢复与移动网络切换测试 |

## 终端仿真

| 能力域 | ai-crt 目标能力 | 优先级 | 验收证据 |
| --- | --- | --- | --- |
| 基础仿真 | VT100、VT102、VT220、VT320、Xterm、Linux console、ANSI | P0 | 标准转义序列单元测试与 `vttest` |
| 扩展仿真 | SCO ANSI、Wyse 50/60、TVI910/TVI925、TN3270 | P1/P2 | 分设备仿真套件和回归基线 |
| 颜色 | 16/256 色、24-bit truecolor、主题与可配置调色板 | P0 | 色表截图和像素断言 |
| 字符属性 | 粗体、下划线、反色、闪烁降级、隐藏文字、删除线 | P0 | 属性状态单元测试 |
| 尺寸控制 | 80/132 列切换、resize、滚动区域、双高/双宽策略 | P1 | 终端状态机与多端尺寸测试 |
| 状态机 | 主屏/备用屏、光标保存、滚动缓冲、tab stop、DEC 模式 | P0 | 状态转换单测和差分模型测试 |
| Unicode | UTF-8、GB18030、UTF-16/UTF-32 等显式编码；宽字符与组合字符 | P0 | CJK、emoji、组合字符、非法序列测试 |
| 输入法 | IME 组合输入、预编辑区、候选提交与粘贴 | P0 | 中/日/韩输入法真机测试 |
| 双向文本 | RTL/Arabic/Hebrew 的终端网格与光标策略 | P1 | Unicode 双向显示专项测试 |
| 鼠标与标题 | Xterm mouse reporting、窗口标题与 OSC 白名单策略 | P1 | 转义序列安全与功能测试 |
| 终端键盘 | VT100/VT220 键盘模式、修饰键、可配置键盘映射 | P1 | 键码矩阵与设备互操作测试 |
| 粘贴安全 | bracketed paste、换行确认、控制字符过滤和超大粘贴保护 | P0 | 注入与截断测试 |
| 搜索与高亮 | 回滚搜索、正则/字面模式、实时高亮、匹配跳转 | P1 | 大缓冲性能与 Unicode 测试 |
| 超链接 | OSC 8/URL 检测、白名单、打开前确认 | P1 | 恶意标题/链接防注入测试 |
| 屏幕阅读 | 语义化辅助树、光标与选区同步 | P1 | NVDA/VoiceOver/TalkBack 测试 |

## 文件传输与会话

| 能力域 | ai-crt 目标能力 | 优先级 | 验收证据 |
| --- | --- | --- | --- |
| SFTP | 浏览、上传、下载、删除、重命名、权限、符号链接和断点续传 | P0 | OpenSSH SFTP 互操作套件 |
| SCP | legacy 与 SFTP-mode SCP；路径转义和危险路径保护 | P0 | OpenSSH 交互与错误注入测试 |
| FTP/FTPS | 明文 FTP 已实现（`ai-crt ftp`：被动 EPSV/PASV，ls/stat/get/put/mkdir/rm/mv/json，已对本地 pyftpdlib 端到端实测）；FTPS（显式/隐式 TLS）、主动模式待实现 | P1 | 多服务端互操作测试 |
| HTTP/HTTPS | 下载、受控上传、重定向、代理、认证与限速 | P1 | 标准服务器与错误状态测试 |
| WebDAV | PROPFIND、GET/PUT、MKCOL、MOVE、COPY、锁策略 | P1 | 主流 WebDAV 服务端测试 |
| S3 | 自定义 endpoint、region、分片上传、对象列表和预签名策略 | P1 | MinIO 与 S3 兼容服务测试 |
| POSIX 扩展 | `posix-rename@openssh.com` 能力探测与原子重命名 | P1 | 支持/不支持服务端双路径测试 |
| 传输队列 | 并发上限、暂停、取消、重试、顺序任务与进度事件 | P0 | 可恢复状态机与故障注入测试 |
| 断点续传 | 偏移校验、临时文件、原子提交、冲突策略和校验和 | P0 | 中断杀进程后恢复测试 |
| 文件同步 | 单向 SFTP 目录同步已实现（`ai-crt sync --direction upload|download [--delete]`，按大小/缺失增量传输，已对 WSL 节点实测上传、增量、下载一致性与删除）；双向同步、include/exclude、干跑待实现 | P1 | 预置目录树和差异回归测试 |
| 站点到站点 | 流式中转或受控 staging，避免本机临时明文暴露 | P1 | 安全审计与断线恢复测试 |
| 文件元数据 | chmod、时间戳、大小写策略、隐藏文件和链接解析 | P1 | 跨文件系统边界测试 |
| 串口传输 | X/Y/Zmodem、Kermit；TFTP 服务按权限显式启用 | P2 | 回环和参考实现互操作测试 |
| 双窗格 UI | 本地/远程目录、过滤、地址栏、书签、同步浏览 | P0 | 桌面和移动响应式 E2E |
| 拖放与剪贴板 | 桌面拖放、文件夹递归规则、剪贴板传输 | P1 | 大批量与小文件边界测试 |
| 会话组织 | 会话树、文件夹、标签组、平铺、克隆、批量启动 | P1 | 布局持久化和崩溃恢复测试 |
| 快速连接 | URL 解析、主机/端口/用户、协议识别和安全提示 | P0 | 编码、IPv6、IDN 与恶意 URL 测试 |

## 工作流、配置与自动化

| 能力域 | ai-crt 目标能力 | 优先级 | 验收证据 |
| --- | --- | --- | --- |
| 会话模型 | 命名会话、继承、默认值、校验、迁移和版本化 | P0 | schema 迁移与 golden fixtures |
| 导入/导出 | XML/JSON 开放格式、选择性导出、敏感字段默认脱敏 | P0 | 跨版本、损坏输入和密钥泄露测试 |
| 批量编辑 | 多会话主机名/IP/端口变更与冲突预检 | P1 | 原子提交和回滚测试 |
| 凭证库 | OS keychain、会话共享凭证、锁定、审计和最小权限 | P0 | 密钥落盘扫描与权限测试 |
| 按钮栏 | 命令按钮、发送范围、确认、脱敏和危险命令策略 | P1 | 多会话发送和注入防护测试 |
| 命令窗口 | 预输入缓冲、历史、发送到活动/全部/分组会话 | P1 | 多会话路由与回显测试 |
| 键盘映射 | 文本、转义序列、快捷键和冲突检测 | P1 | 平台键码矩阵测试 |
| 日志与录制 | 网关 SSH 会话原始输出日志已实现（`serve/desktop/gui` 的 `--log-dir` 或 `AI_CRT_LOG_DIR`，每会话一个 `session-<millis>-ssh-<host>-<port>.log`，已用 fleet smoke 实测捕获终端输出）；Telnet 日志、时间戳/脱敏、轮转、午夜切分、回放待实现 | P1 | 敏感信息扫描与回放一致性测试 |
| 脚本运行时 | 独立稳定的 Rust/Lua/WASM 脚本 API，明确版本兼容策略 | P1 | 沙箱、超时、取消与权限测试 |
| 脚本录制 | 将会话动作导出为受支持脚本，不承诺旧专有 COM API | P2 | 录制-重放一致性测试 |
| CLI | 连接、传输、同步、密钥和配置管理命令 | P0 | 非交互退出码与机器可读输出测试 |
| HTTP API | 鉴权、会话控制、文件任务、审计和 OpenAPI 契约 | P1 | OpenAPI 校验与越权测试 |
| WebSocket/WebTransport | 终端字节流、输入确认、背压、重连和事件订阅 | P0 | 延迟、顺序、断线和慢消费者测试 |

## 安全、治理与部署

| 能力域 | ai-crt 目标能力 | 优先级 | 验收证据 |
| --- | --- | --- | --- |
| 加密传输 | 所有 Web/API 使用 TLS，网关到 Agent 使用 mTLS 或等价机制 | P0 | 证书轮换、过期和拒绝降级测试 |
| 主机校验 | 所有网络协议默认验证主机证书或固定密钥 | P0 | MITM 与错误证书测试 |
| 密钥材料 | 不把密码、私钥或 token 写入普通配置/日志/崩溃转储 | P0 | 仓库、日志和内存转储扫描 |
| 扩展密钥 | PKCS#11、PKCS#12、Windows CNG、macOS Keychain/SmartCard | Gated | 各平台真实模块或明确支持矩阵 |
| Kerberos/GSSAPI | 可选企业单点登录 | P2 | 域环境互操作测试 |
| 多租户 | RBAC、项目/工作区隔离、配额和审计 | P1 | 跨租户 IDOR 与策略测试 |
| 会话审计 | 谁在何时连接何主机，命令/文件操作可配置审计 | P1 | 不可抵赖日志与脱敏测试 |
| 安全策略 | 禁止算法、旧协议、代理与剪贴板策略、会话超时 | P1 | 策略优先级与绕过测试 |
| FIPS | 支持平台 FIPS provider；认证声明必须取得独立证书 | Gated | FIPS 证书、算法清单和回归报告 |
| 供应链接制 | SBOM、许可证清单、依赖扫描、镜像签名、构建 attestation | P0 | CI artifact、sigstore 和漏洞报告 |
| 桌面发布 | Windows x64/arm64；macOS universal/arm64；Linux x86_64/aarch64 | P0 | 安装、卸载、升级和签名验证 |
| 移动发布 | Android arm64-v8a/x86_64；iOS/HarmonyOS 按商店规则打包 | P1 | 真机、商店/企业分发与权限测试 |
| 浏览器 | 响应式 PWA，核心操作不依赖原生插件 | P0 | Chromium/Firefox/Safari 与移动浏览器 |
| 服务部署 | 单二进制、Docker/OCI 多架构镜像、Helm、Kubernetes | P0 | kind/K3s 安装、升级、健康检查与回滚 |
| Agent 模式 | 内网 Agent 主动外联网关，避免暴露每台主机端口 | P1 | 断线重连、mTLS 和排空升级测试 |
| 可观测性 | OpenTelemetry、Prometheus、结构化日志、健康/就绪探针 | P1 | trace、指标和告警端到端测试 |

## 平台边界说明

| 平台 | 实现原则 |
| --- | --- |
| Windows | Rust 原生客户端，支持 ConPTY、串口、系统证书库；签名安装包 |
| macOS | Rust 原生客户端，支持 PTY、Keychain 和公证；app 与 CLI 共用核心 |
| Linux | 原生客户端与无头服务，支持 PTY、串口、systemd 和容器部署 |
| Android | Kotlin/Compose 外壳加载共享 Rust 核心或内嵌网关；x86_64 仅用于模拟器与受支持设备 |
| iOS | SwiftUI 外壳与共享核心；后台网络、本地 Shell 和文件系统受 App Store 沙箱约束 |
| HarmonyOS | ArkTS/原生外壳与共享核心；USB/本地进程能力按设备开放接口验证 |
| 浏览器 | 通过 Web UI + 服务端 Rust 网关访问 TCP/串口/SSH，浏览器不直连原始 TCP |

## 尚未由参考文档证明的行为

以下项目必须建立独立测试，不能从 README 推断为“已完成”：

1. Terminal conformance：用 `vttest`、TMUX、vim、htop、emacs、less、shell 和自定义 ESC/CSI/OSC 序列建立屏幕状态差分测试。
2. Unicode/IME：覆盖 CJK 宽字符、组合字符、字形簇、RTL、GB18030、非法 UTF-8、超大粘贴与 bracketed paste。
3. SSH 互操作：OpenSSH 8.x-10.x、Dropbear、设备 SSH 的算法协商、认证、重协商、keepalive、转发和证书。
4. SFTP/SCP：断点续传、临时文件原子替换、符号链接、chmod/chown、大文件（>4 GiB）、特殊文件名与服务器无 POSIX rename 的回退。
5. FTP/FTPS/WebDAV/S3：主动/被动模式、TLS 证书错误、重定向、分片上传、代理和限速。
6. Telnet/串口：NAWS/LFLOW、TLS、虚拟串口回环、波特率/流控和异常断线。
7. 凭证安全：导出时敏感字段默认省略、内存与日志扫描、密钥库锁定、剪贴板清理和崩溃转储。
8. 多会话发送：活动会话、全部会话、标签组与可见会话的精确路由，发送前确认和防误触。
9. 移动端约束：Android USB OTG 实机、后台保活策略、iOS/HarmonyOS 沙箱边界与网络切换恢复。
10. 性能：输入到屏幕渲染 p95/p99、10,000+ 行回滚、24-bit 大块输出、文件并发和慢消费者背压。
11. 可访问性：键盘完整导航、焦点可见、屏幕阅读器名称/状态和对比度。
12. 交付物：多架构制品校验和、SBOM、签名、Helm dry-run、Kubernetes 升级与回滚。

## 建议实施顺序

1. 建立 Rust workspace、终端状态机、SSH2、SFTP/SCP、本地会话存储和 CLI，形成可运行 P0。
2. 加入 Axum WebSocket 网关、Web 终端/双窗格文件 UI、凭证库和审计，形成浏览器闭环。
3. 完成传输队列、断点续传、同步、导入导出、会话树和恢复机制。
4. 补齐 Telnet/TLS、串口、FTP/FTPS、WebDAV、S3、脚本沙箱和高级终端兼容。
5. 接入跨平台安装包、Android/iOS/HarmonyOS 外壳、多架构 OCI、Helm/Kubernetes 和完整 CI/CD。
6. 通过上述开放验证任务后再逐项把状态从“计划”改为“已验证”，禁止以构建成功替代行为兼容。
