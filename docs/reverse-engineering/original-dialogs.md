# 原程序 UI 资源与脚本 API 清单

通过 pefile 静态解析 `SecureCRT.exe`、`SecureFX.exe` 及其 UI/协议模块的 PE 资源（RT_DIALOG/RT_MENU/RT_STRING）得到。
控件级布局仍在持续解析中；下面记录各模块对话框标题、资源统计与 SecureCRT 脚本对象参考。

## 各模块对话框标题（资源 RT_DIALOG）

### SecureCRT.exe

- 大小: 5518504 字节；资源类型: ACCELERATOR,AFX_DIALOG_LAYOUT,DIALOG,GROUP_ICON,ICON,MANIFEST,MENU,MESSAGETABLE,PNG,STRING,TOOLBAR,TYPELIB,VERSION; 加速键表: 4; 菜单资源: 10; 对话框: 27; 字符串资源: 214
- 对话框标题: 按键映射编辑器 | Zmodem 传输 | 页面设置 | 加载配置文件 | CRT | Xmodem 传输 | 映射按钮 | 新建按钮栏 | SecureCRT | TFTP 本地目录 | 粘贴为引用 | 按钮管理 | 请输入 RDP 密码 |  - Python 签名验证错误 | 锁定会话 | 解锁会话 | 锁定所选会话 | 解锁所选会话 | 按钮栏管理 | 重命名按钮栏 | 多行粘贴确认 | 对话框 | 便签编辑器属性 | 命令窗口属性

### SecureFX.exe

- 大小: 441856 字节；资源类型: GROUP_ICON,ICON,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 0; 字符串资源: 0

### ClientConfigUI96U.dll

- 大小: 3597496 字节；资源类型: AFX_DIALOG_LAYOUT,DIALOG,DLGINIT,GROUP_ICON,ICON,MANIFEST,MENU,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 1; 对话框: 87; 字符串资源: 0
- 对话框标题: 无法迁移 | 保存会话 | 修改图标 | 配色方案 | 防火墙属性 | 新建配色方案 | 请输入防火墙用户名 | 请输入防火墙密码 | 选项 | 高级
高级 | 直通打印属性 | ANSI 颜色 | 外观
全局外观 | 自动会话
自动会话 | 编辑文件类型 | 文件类型
文件类型 | 文件传输
文件传输 | 常规
常规 | 防火墙
防火墙 | 打印
全局打印 | 声音
声音 | 标签/平铺窗口
标签/平铺窗口 | 终端
终端 | 视图
视图 | 网页浏览器
网页浏览器设置 | 窗口和文本外观
窗口和文本外观 | 连接
连接 | Emacs
Emacs 兼容性 | 高级
高级终端仿真 | 模式
仿真模式 | 仿真
仿真 | 日志文件 | 预期/发送属性 | 登录操作
登录操作 | 映射选定按键 | 映射按键 | 映射按键
映射按键 | 打印
会话打印 | 窗口
会话窗口 | AppName | 高级 | 筛选器属性 | 配置路径 | 个人数据位置 | 个人数据文件夹 | 导出设置 | 编辑关键字 | 创建密码 | 输入密码 | TFTP 服务器 | 对话框 | 修改或重置密码 | 新建颜色调色板 | 关键字高亮显示 |  - 签名验证错误 | 新建关键字列表 | 高级
高级关键字高亮显示 | 状态栏 | 文本导入向导 | 筛选器
筛选器 | 关键字列表属性 | 应用默认会话修改 | 密码不匹配 | 凭据属性 | 管理已保存的凭据 | 凭据
凭据 | 配置数据库

### CommonUI96U.dll

- 大小: 1684480 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,CURSOR,DIALOG,GROUP_CURSOR,GROUP_ICON,ICON,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 18; 字符串资源: 0
- 对话框标题: 创建证书 | 浏览文件夹 | 许可证 | 关于 | 致谢 | 历史记录 | AppName | VPropertyTreeDialog

### ConnectDialog96U.dll

- 大小: 2802360 字节；资源类型: ACCELERATOR,AFX_DIALOG_LAYOUT,BITMAP,DIALOG,GROUP_ICON,ICON,MANIFEST,MENU,MESSAGETABLE,PNG,STRING,TOOLBAR,VERSION; 加速键表: 4; 菜单资源: 3; 对话框: 12; 字符串资源: 65
- 对话框标题: 连接 | 快速连接 | 程序数据文件夹 | 快捷方式名称 | 请输入主机名 | 新建会话向导 | 应用程序 | 查找会话 | 复制会话

### TransferUI96U.dll

- 大小: 7590064 字节；资源类型: ACCELERATOR,AFX_DIALOG_LAYOUT,DIALOG,GROUP_ICON,ICON,MANIFEST,MENU,MESSAGETABLE,PNG,STRING,TOOLBAR,TYPELIB,VERSION; 加速键表: 1; 菜单资源: 2; 对话框: 43; 字符串资源: 241
- 对话框标题: 同步会话属性 | 请输入用户名 | 请输入密码 | 请输入账户名 | 打开 URL | 打开方式 | 手动下载 | 手动上传 | 切换目录 | 创建文件夹 | 删除 | 打开远程未知类型的文件 | 打开远程文件 | 常规 | 恢复传输 | 引用命令 | 确认替换文件 | 确认上传 | 选择传输类型 | 目录树检测失败 | 请输入代理用户名 | 请输入代理密码 | 请输入响应 | 安全 | 确认使用缓存文件 | 删除队列项 | 选择目标 | 同步 | 替代用户登录 | 管理书签 | 任务属性 | 计划任务管理器 | 复制书签 | 证书验证

### FTP.dll

- 大小: 790528 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 0
- 对话框标题: FTP
FTP 选项 | 新建会话向导

### FTPSSL.dll

- 大小: 809984 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 4; 字符串资源: 0
- 对话框标题: FTP
FTP 选项 | 新建会话向导 | TLS 选项

### HTTP.dll

- 大小: 798720 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 0
- 对话框标题: HTTP
HTTP 选项 | 新建会话向导

### HTTPS.dll

- 大小: 812544 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 4; 字符串资源: 0
- 对话框标题: HTTP
HTTP 选项 | 新建会话向导 | TLS 选项

### RDP.dll

- 大小: 934560 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,GROUP_ICON,ICON,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 5; 字符串资源: 0
- 对话框标题: RDP
RDP 选项 | 新建会话向导 | 高级
RDP 高级选项

### Raw.dll

- 大小: 764416 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 1
- 对话框标题: Raw
Raw 选项 | 新建会话向导

### Rlogin.dll

- 大小: 768000 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 1
- 对话框标题: RLogin
RLogin 选项 | 新建会话向导

### SCP.dll

- 大小: 783520 字节；资源类型: MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 0; 字符串资源: 0

### SFTP.dll

- 大小: 785056 字节；资源类型: MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 0; 字符串资源: 0

### SSH2.dll

- 大小: 1288704 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 5; 字符串资源: 6
- 对话框标题: SFTP 会话
SFTP 会话选项 | 监控服务器属性 | X11
X11 转发 | 新建会话向导

### Serial.dll

- 大小: 470688 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,DLGINIT,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 1
- 对话框标题: 串口
串口选项 | 新建会话向导

### Tapi.dll

- 大小: 479232 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 5; 字符串资源: 0
- 对话框标题: 呼叫进度 | TAPI
TAPI 选项 | 高级
TAPI 高级选项 | 新建会话向导

### Telnet.dll

- 大小: 811168 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 1
- 对话框标题: Telnet
Telnet 选项 | 新建会话向导

### TelnetSsl.dll

- 大小: 815784 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,STRING,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 1
- 对话框标题: Telnet
Telnet 选项 | 新建会话向导

### Local.dll

- 大小: 783872 字节；资源类型: AFX_DIALOG_LAYOUT,BITMAP,DIALOG,MANIFEST,MESSAGETABLE,VERSION; 加速键表: 0; 菜单资源: 0; 对话框: 3; 字符串资源: 0
- 对话框标题: 本地 Shell
本地 Shell | 新建会话向导

## SecureCRT 脚本 API 对象（CHM “Script Objects Reference”）

### SecureCRT: 283 个对象，71 个方法，180 个属性

- **AccessControlEntry**: AccessControlEntry, AccessControlEntry_Flags, AccessControlEntry_Mask, AccessControlEntry_Name, AccessControlEntry_Type
- **Agent**: Agent, Agent_AddKey
- **Application**: Application
- **Arguments**: Arguments
- **Clipboard**: Clipboard
- **CommandWindow**: CommandWindow
- **Connection**: Connection, Connection_AddChallengeResponse, Connection_AuthenticationMethods, Connection_AutoAcceptHostkey, Connection_Connect, Connection_CreateExec, Connection_DebugLevel, Connection_DebugLogFile, Connection_Disconnect, Connection_Exec, Connection_FileSystemObject, Connection_FirewallHostname, Connection_FirewallPassword, Connection_FirewallPort, Connection_FirewallType, Connection_FirewallUsername, Connection_GetConfigValue, Connection_HostKeyDatabasePath, Connection_Hostname, Connection_Identify, Connection_IsConnected, Connection_KexMethods, Connection_Password, Connection_Port, Connection_PortForwards, Connection_PrivateKeyFile, Connection_RemoteFQDN, Connection_RemoteForwards, Connection_RemoteIdentString, Connection_RemoteIp, Connection_RemoteProduct, Connection_RemoteVersion, Connection_ServerCipherAlgorithms, Connection_ServerCompressionAlgorithms, Connection_ServerHostKeyAlgorithms, Connection_ServerKexAlgorithms, Connection_ServerMacAlgorithms, Connection_SetConfigValue, Connection_SetPrivateKeyFile, Connection_Shell, Connection_StartAllForwards, Connection_StopAllForwards, Connection_TryAllAgentKeys, Connection_Username
- **Dialog**: Dialog
- **FileInformation**: FileInformation, FileInformation_AccessTime, FileInformation_AccessTimePresent, FileInformation_Acl, FileInformation_AclPresent, FileInformation_AllocationSize, FileInformation_AllocationSize64, FileInformation_AllocationSizePresent, FileInformation_AppendOnly, FileInformation_AppendOnlyPresent, FileInformation_Archive, FileInformation_ArchivePresent, FileInformation_CaseInsensitive, FileInformation_CaseInsensitivePresent, FileInformation_ChangeTime, FileInformation_ChangeTimePresent, FileInformation_Compressed, FileInformation_CompressedPresent, FileInformation_CreateTime, FileInformation_CreateTimePresent, FileInformation_Encrypted, FileInformation_EncryptedPresent, FileInformation_Gid, FileInformation_Group, FileInformation_Hidden, FileInformation_HiddenPresent, FileInformation_Immutable, FileInformation_ImmutablePresent, FileInformation_LinkCount, FileInformation_LinkCountPresent, FileInformation_MimeType, FileInformation_MimeTypePresent, FileInformation_ModifyTime, FileInformation_ModifyTimePresent, FileInformation_Owner, FileInformation_OwnerGroupPresent, FileInformation_PermissionPresent, FileInformation_Permissions, FileInformation_Readonly, FileInformation_ReadonlyPresent, FileInformation_Size, FileInformation_Size64, FileInformation_SizePresent, FileInformation_Sparse, FileInformation_SparsePresent, FileInformation_Sync, FileInformation_SyncPresent, FileInformation_System, FileInformation_SystemPresent, FileInformation_TextHintPresent, FileInformation_Type, FileInformation_Uid, FileInformation_UidGidPresent
- **FileTransfer**: FileTransfer
- **FileTransferObject**: FileTransferObject, FileTransferObject_Ascii, FileTransferObject_AutoDeleteSourceFiles, FileTransferObject_DestinationFileSystemObject, FileTransferObject_DestinationPath, FileTransferObject_Execute, FileTransferObject_OverWrite, FileTransferObject_PreservePermissions, FileTransferObject_PreserveTimestamps, FileTransferObject_SourceFileSystemObject, FileTransferObject_SourcePath
- **GlobalConfig**: GlobalConfig, GlobalConfig_CommonHostKeyDatabase, GlobalConfig_HostKeyDatabase
- **GlobalConfiguratiion**: GlobalConfiguratiion
- **HostKeyDatabase**: HostKeyDatabase, HostKeyDatabase_AddKey, HostKeyDatabase_Path
- **IAccessControlList**: IAccessControlList, IAccessControlList_Add, IAccessControlList_Count, IAccessControlList_Item, IAccessControlList_Remove
- **IBinaryStream**: IBinaryStream, IBinaryStream_AtEndOfStream, IBinaryStream_Close, IBinaryStream_LastReadTimedOut, IBinaryStream_Position, IBinaryStream_Position64, IBinaryStream_Read, IBinaryStream_ReadAll, IBinaryStream_ReadTimeOut, IBinaryStream_Skip, IBinaryStream_Write
- **IDriveObject**: IDriveObject, IDriveObject_AvailableSpace, IDriveObject_DriveLetter, IDriveObject_DriveType, IDriveObject_FileSystem, IDriveObject_FreeSpace, IDriveObject_IsReady, IDriveObject_Path, IDriveObject_RootFolder, IDriveObject_SerialNumber, IDriveObject_TotalSize, IDriveObject_UniqueVolumeName, IDriveObject_VolumeName
- **IFileCollection**: IFileCollection, IFileCollection_Count, IFileCollection_Item
- **IFileObject**: IFileObject, IFileObject_Attributes, IFileObject_DateCreated, IFileObject_DateLastAccessed, IFileObject_DateLastModified, IFileObject_Name, IFileObject_OpenAsBinaryStream, IFileObject_OpenAsTextStream, IFileObject_ParentFolder, IFileObject_Path, IFileObject_SetStat, IFileObject_Size, IFileObject_Size64, IFileObject_Stat
- **IFileSystemObject**: IFileSystemObject, IFileSystemObject_ChangeDirectory, IFileSystemObject_CopyFile, IFileSystemObject_CopyFolder, IFileSystemObject_CreateBinaryFile, IFileSystemObject_CreateFolder, IFileSystemObject_CreateTextFile, IFileSystemObject_DeleteFile, IFileSystemObject_DeleteFolder, IFileSystemObject_Drives, IFileSystemObject_FileExists, IFileSystemObject_FolderExists, IFileSystemObject_Get, IFileSystemObject_GetDrive, IFileSystemObject_GetFile, IFileSystemObject_GetFolder, IFileSystemObject_GetTempFolder, IFileSystemObject_HashFile, IFileSystemObject_LStat, IFileSystemObject_MoveFile, IFileSystemObject_MoveFolder, IFileSystemObject_OpenBinaryFile, IFileSystemObject_OpenTextFile, IFileSystemObject_Put, IFileSystemObject_SetStat, IFileSystemObject_Stat
- **IFolderCollection**: IFolderCollection, IFolderCollection_Count, IFolderCollection_Item
- **IFolderObject**: IFolderObject, IFolderObject_Attributes, IFolderObject_DateCreated, IFolderObject_DateLastAccessed, IFolderObject_DateLastModified, IFolderObject_Files, IFolderObject_Name, IFolderObject_ParentFolder, IFolderObject_Path, IFolderObject_Rescan, IFolderObject_SetStat, IFolderObject_Size, IFolderObject_Size64, IFolderObject_Stat, IFolderObject_SubFolders
- **IPortForwardCollection**: IPortForwardCollection, IPortForwardCollection_Add, IPortForwardCollection_Count, IPortForwardCollection_Item, IPortForwardCollection_Remove
- **IRemoteExecute**: IRemoteExecute, IRemoteExecute_Begin, IRemoteExecute_BinIn, IRemoteExecute_BinOut, IRemoteExecute_BinaryMode, IRemoteExecute_Columns, IRemoteExecute_Command, IRemoteExecute_ExitCode, IRemoteExecute_ForwardAgent, IRemoteExecute_Rows, IRemoteExecute_SetEnvironment, IRemoteExecute_Status, IRemoteExecute_StdErr, IRemoteExecute_StdIn, IRemoteExecute_StdOut, IRemoteExecute_Subsystem, IRemoteExecute_TerminalType, IRemoteExecute_UsePty, IRemoteExecute_Wait
- **ITextStream**: ITextStream, ITextStream_AtEndOfLine, ITextStream_AtEndOfStream, ITextStream_Close, ITextStream_Column, ITextStream_LastReadTimedOut, ITextStream_Line, ITextStream_Read, ITextStream_ReadAll, ITextStream_ReadLine, ITextStream_ReadTimeOut, ITextStream_ReadUntil, ITextStream_Skip, ITextStream_SkipLine, ITextStream_Write, ITextStream_WriteBlankLines, ITextStream_WriteLine
- **License**: License, License_AcceptEvaluationLicense, License_EvaluationDaysLeft, License_IsRegistered, License_LicenseData, License_LicenseFileUsed, License_Location, License_Revision, License_Version
- **PortForwardObject**: PortForwardObject, PortForwardObject_Application, PortForwardObject_Arguments, PortForwardObject_BindAddress, PortForwardObject_BoundPort, PortForwardObject_DestinationAddress, PortForwardObject_DynamicForward, PortForwardObject_Name, PortForwardObject_Start, PortForwardObject_Stop
- **Screen**: Screen
- **Session**: Session
- **SessionConfiguration**: SessionConfiguration
- **Tab**: Tab
- **Window**: Window

