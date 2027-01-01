# 原程序菜单、按钮栏与命令清单

来源：PE 资源 RT_MENU/R_T_ACCELERATOR/RT_TOOLBAR 解析 + `Menus/default.mnu` 文本 + CHM Menus 章节主题。

## SecureCRT.exe 菜单资源（10 个，加速键表 4 个）

### 菜单 #128
```text
  文件(&F) [popup]
    连接(&C)...?Alt+C
    快速连接(&Q)...?Alt+Q
    在标签/平铺窗口中连接(&B)...?Alt+B
    连接本地终端(&E)?Alt+Shift+L
```
### 菜单 #132
```text
  Popup [popup]
    复制(&C)
    粘贴(&P)
    复制并粘贴
    粘贴为引用(&Q)
```
### 菜单 #249
```text
  Popup [popup]
    重命名(&M)
    重置名称(&T)
    重新连接(&R)
    断开连接(&D)
```
### 菜单 #258
```text
  Popup [popup]
    撤销?Ctrl+Z
```
### 菜单 #259
```text
  Popup [popup]
    新建按钮(&N)...
    编辑按钮(&E)...
    左移按钮(&L)
    右移按钮(&R)
    删除按钮(&D)
    管理按钮(&M)...
```
### 菜单 #265
```text
  用户定义 [popup]
    打开会话
    在标签中打开会话
    执行脚本
    发送字符串
```
### 菜单 #279
```text
  Popup [popup]
    发送 ASCII(&A)...
    发送二进制...
    发送 Kermit(&K)...
    发送 Xmodem(&X)...
    发送 Ymodem(&Y)...
    发送 Zmodem(&Z)...
```
### 菜单 #329
```text
  Popup [popup]
    复制(&C)
    全选(&A)
```
### 菜单 #348
```text
  Popup [popup]
    保存(&S)?Ctrl+S
    另存为(&A)?Ctrl+Shift+S
```
### 菜单 #395
```text
  Popup [popup]
    撤销
    重做
```

## ClientConfigUI96U.dll 菜单资源（1 个，加速键表 0 个）

### 菜单 #5065
```text
  添加其他 [popup]
    本地 shell(&L)
    便签(&S)
```

## ConnectDialog96U.dll 菜单资源（3 个，加速键表 4 个）

### 菜单 #131
```text
  PopupSession [popup]
    连接终端(&L)?Ctrl+Alt+T
    在新窗口中连接(&W)?Ctrl+Alt+W
    在新标签组中连接(&G)?Ctrl+Alt+G
    连接文件传输(&O)?Alt+X
    同时连接两者(&B)
```
### 菜单 #144
```text
  PopupCommand [popup]
    发送命令(&S)?Enter
  送命令到 [popup]
    所有会话(&A)?Shift+Enter
    所选标签组(&G)
    可见会话(&V)
```
### 菜单 #151
```text
  PopupSession [popup]
    重命名(&M)
    重置名称(&T)
    重新连接(&R)
    断开连接(&D)
    关闭(&C)?Del
```

## TransferUI96U.dll 菜单资源（2 个，加速键表 1 个）

### 菜单 #129
```text
  文件(&F) [popup]
  新建(&W) [popup]
  ꜞ文件夹(&F)...?Ctrl+Shift+N
```
### 菜单 #132
```text
  文件夹 [popup]
    打开(&O)
    下载(&L)
    上传(&A)
```

## Menus/default.mnu（安装包自带按钮栏/快捷键定义）

- 加速键（Accelerator）：Connect = VIRTKEY | ALT；Connect in Tab/Tile = VIRTKEY | ALT；Connect Local Shell = VIRTKEY | ALT | SHIFT；Open Scratchpad = VIRTKEY | ALT | SHIFT；New SFTP Tab = VIRTKEY | ALT；Quick = VIRTKEY | ALT；Go to Command Window = VIRTKEY | ALT；Go to Session Manager = VIRTKEY | ALT；Go to Command Manager = VIRTKEY | ALT；Go to Active Sessions = VIRTKEY | ALT；Zoom in = VIRTKEY | CTRL；Zoom out = VIRTKEY | CTRL；Zoom reset = VIRTKEY | CTRL
- 命令字符串表（Stringtable，共 30 条）:
  - `Connect` — C
  - `Connect in Tab/Tile` — B
  - `Connect Local Shell` — L
  - `Open Scratchpad` — S
  - `New SFTP Tab` — P
  - `Quick` — Q
  - `Go to Command Window` — G
  - `Go to Session Manager` — M
  - `Go to Command Manager` — J
  - `Go to Active Sessions` — Z
  - `Zoom in` — 0xBB
  - `Zoom out` — 0xBD
  - `Zoom reset` — 0
  - `Open File` — Open a file
  - `Clone Session` — Clone current session\nClone Session
  - `Lock Session` — Lock/Unlock current session\nLock/Unlock Session
  - `Session Manager` — Go to the Session Manager\nSession Manager

## SecureCRT CHM 菜单章节主题

Menus、System Menu、File Menu、Edit Menu、View Menu、Options Menu、Transfer Menu、Script Menu、Tools Menu、Window Menu、Help Menu

## SecureFX CHM 菜单章节主题

Menus、System Menu、File Menu、Edit Menu、View Menu、Options Menu、Tools Menu、Window Menu、Help Menu

