# 已安装 SecureCRT / SecureFX 9.6.3 实时界面结构（UI Automation 观测）

观测对象：本机运行中的 `D:\Application\SecureCRT SecureFX_9.6.3_x64_绿色汉化版-20250613\SecureCRT.exe`
（进程内同时存在 SecureFX 主窗口与 SecureCRT 主窗口）。方法：Windows UI Automation 只读遍历窗口控件树
（ControlViewWalker），记录控件类型、名称、AutomationId、类名与矩形（像素），不修改原程序状态。

## SecureCRT 主窗口：「<会话主机> - 未连接 - SecureCRT」（类 `VanDyke Software - SecureCRT`）

| 区域 | 控件（UIA 观测） | 尺寸/位置 |
| --- | --- | --- |
| 菜单栏 | Pane「菜单栏」(BCGPToolBar, id 32911) | 1920×25，顶部 |
| 工具栏 | Pane「工具栏」(BCGPToolBar, id 32912)，内含主机快速输入框 Edit id 32819「输入主机 <Alt+R>」 | 1920×25；输入框 144×24 |
| 会话管理器（左侧停靠） | Pane「会话管理」(BCGPControlBar, id 33216)：工具条(id 138)、筛选框 Edit id 11554「按文件夹/会话名称筛选 <Alt+I>」、树 SysTreeView32 (id 1036) | 栏宽 64（收起）/展开后树 62×622；可拖动分隔条 BCGPSlider 6px |
| 会话工作区 | MDIClient 内的多个子窗口（标题为会话主机名，如 `192.168.5.11`、`36.133.126.30`、`36.133.126.30 (1)`），每个子窗口为终端视图 AfxFrameOrView140u | 子窗口 1844×667；MDI 区域 1850×696 |
| 标签栏 | BCGPTabWnd（带关闭/滚动小按钮 15×15） | 1850×696 |
| 命令窗口（底部停靠） | Pane「发送命令到活动会话」(BCGPControlBar, id 32913)，内含多行 Edit id 1176 | 高 234；多行输入区 1918×205；上方分隔条 6px |
| 状态栏 | Pane「就绪」(BCGPStatusBar, id 59393) | 1920×23 |

布局顺序（自上而下）：菜单栏 → 工具栏（主机快速输入）→ [左侧会话管理器 | 分隔条 | 右侧标签/终端 MDI 区 + 底部命令窗口] → 分隔条 → 状态栏。

## SecureFX 主窗口：「SecureFX」（类 `SecureFX_MainFrame`）

| 区域 | 控件 | 尺寸 |
| --- | --- | --- |
| 菜单栏 | Pane「菜单栏」(BCGPToolBar, id 59398) | 1920×26 |
| 工具栏 | Pane「工具栏」(id 42959)，含 Edit id 43017「输入主机 <Alt+R>」 | 751×26；输入框 144×24 |
| 传输队列（底部停靠面板） | Pane「传输队列」(BCGPControlBar, id 42929) → SysListView32 id 1317 + SysHeader32 表头 | 高 291；列表 1916×260；与上方 MDI 区间分隔条 6px |
| 主工作区（本地/远程双窗格） | MDIClient → 子窗口「本地 (计算机名)」：地址栏 BCGPToolBar id 59392（路径 ComboBox id 1436/Edit 1001，过滤 ComboBox id 1437/Edit 1001）、左侧目录树 SysTreeView32(200×552)、右侧文件列表 SysListView32(1670×552)；子窗口状态栏「N 个条目」id 59393 | 子窗口 1881×604 |
| 标签栏 | BCGPTabWnd + 关闭按钮 | — |
| 状态栏 | Pane「就绪」(id 59393) | 1920×23 |

## 与 ai-crt 网页界面的对齐情况（本轮已实现）

- 新增顶部**菜单栏**（对应 SecureCRT 菜单栏）：文件(&F)（连接、断开、重新连接、连接演示会话）、编辑(&E)（复制/粘贴/全选，对应终端选区与剪贴板）、查看(&V)（放大/缩小/重置缩放、会话管理器、检查器）、选项(&O)（已知主机、保存当前会话、导出会话）、传输(&T)（刷新远程目录、下载所选、上传文件）、工具(&T)（命令窗口、检查更新）、窗口(&W)（切换会话/检查器面板）、帮助(&H)（关于）。
- 新增底部**命令窗口**「发送命令到活动会话」（单行输入 + 发送按钮，Enter 发送，写入活动会话 PtyInput，等价于原程序底部预输入命令栏）。
- 新增终端缩放控制（对应原程序 View→Zoom in/out/reset，快捷键 Ctrl+0xBB/0xBD/0）。
- 状态栏保留连接状态、编码、协议、终端尺寸（对应原程序状态栏）。
- 验证：`npm run build`、`npm test`（6 通过、0 失败）、`tools/ui-smoke.mjs`（桌面渲染、演示会话、控件、移动端布局、抽屉）全部通过。

## 尚待对齐（后续迭代）

- 会话管理器树（文件夹/会话层级、筛选框 Alt+I、图标/右键菜单）
- 多标签/平铺工作区与「连接终端 / 新窗口 / 新标签组 / 连接文件传输 / 同时连接两者」
- 按钮栏/按钮管理器与 `default.mnu` 命令（Clone Session、Lock Session、New SFTP Tab、Scratchpad、Go to Command Manager、Active Sessions…）
- 命令管理器、活动会话管理器、暂存器（Scratchpad）
- 传输队列面板（底部停靠、暂停/恢复/重试）与 SecureFX 本地/远程双窗格地址栏/过滤框
- 完整会话选项对话框（终端/仿真/键映射/颜色/关键字高亮/日志/预期发送/防火墙/打印）与全局选项
