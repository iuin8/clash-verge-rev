<!-- Release-notes skeleton. Entries accumulate in ./Changelog.md as PRs land;
     before publishing a release, distill them:
     - user-visible changes only — no dev tooling, CI fixes, or refactors whose
       effect is already covered by another entry
     - describe outcomes, not internals: no internal module names, IPC or
       protocol details, or implementation mechanics — write what the user
       observes, not how the code achieves it
     - one line per theme: merge entries that share a root cause
     - each entry fits a single readable line (about 60 CJK characters); if it
       overflows, it is packing multiple themes or detail that belongs in the
       linked issue/PR — split it or drop the detail
     - line grammar: open with a verb (修复/新增/优化), with the platform
       first (Windows/macOS/Linux) when the change is platform-specific;
       merge sub-symptoms as 主题：症状、症状; full-width punctuation,
       「」 for UI labels, backticks for config keys and commands
     - omit the redundant suffix 「的问题」; end with the concrete symptom
       or outcome instead
     - platform entries sit under their platform heading (bold, emoji
       prefixed, ordered Windows/macOS/Linux, combined for pairs like
       macOS/Linux) at the end of their section;
       scripts-workflow/group_platforms.sh regroups, --check verifies
     HTML comments are stripped by the update dialog's sanitizer and hidden on
     GitHub, so they never reach users. -->
## v2.6.0-fa.0

> [!IMPORTANT]
> 这是基于上游 v2.6.0-rc 的个人 fork 版本。
> Mihomo 内核：v1.19.35-fa.1214。
> 本次同步保持 Profile Bundle 与 OpenP2P 行为不变；上游 locale 文件与上游的偏离归零。

### 🐞 修复问题

- 修复订阅的规则、代理组、节点编辑器快速连续操作时条目可能重复或错位
- 修复订阅切换期间离开页面后，最后选择的订阅可能未生效
- 修复订阅响应过大导致内存占用过高，限制单次下载为 4 MiB
- 修复全局模式默认停在 `DIRECT` 或 `REJECT` 导致流量未经代理
- 修复检测更新后又发布新版时，应用内更新失败
- 修复手动「检查更新」时弹窗不显示版本号与说明的问题

### 🚀 优化改进

- Mihomo 内核升级至 v1.19.35
- 优化设置页打开开销，布局设置弹窗首次打开时才加载图标
- 优化连接、规则和日志页切换后保留筛选条件

## v2.5.10-fa.13

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### 🐞 修复问题

- 修复无服务或管理员权限时仍可开启 EasyTier「TUN 模式」开关、设置无法生效的问题

## v2.5.10-fa.12

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### 🐞 修复问题

- 修复切换「TUN 模式」后首次访问内网与 Kubernetes 域名需等待十余秒的问题
- 修复配置重载会重建全部出站、打断正在使用的内网连接的问题

## v2.5.10-fa.11

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### 🐞 修复问题

- 修复内核重启后旧 TUN 设备残留、overlay 地址被占用的问题
- 修复内核重启后首次访问内网与 Kubernetes 域名可能失败的问题

## v2.5.10-fa.9

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### 🐞 修复问题

- 修复手动「检查更新」时弹窗不显示版本号与说明的问题

## v2.5.10-fa.8

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。
> OpenP2P 配置已改为顶层 `x-openp2p`；旧配置不兼容，需重新导入。

### ✨ 新增功能

- macOS OpenP2P 改为单文件订阅：导入 YAML 生成订阅卡，可查看/编辑源文件、激活并加入 Profile Bundle
- macOS OpenP2P 复用 Profile 通用能力：可编辑名称/描述、更新间隔并参与自动更新

### 🚀 优化改进

- macOS OpenP2P 配置收敛为顶层 `x-openp2p`：mihomo 代理/规则/DNS 与账号配置分离
- macOS OpenP2P 凭据在导入时转存 0600 文件，运行 profile/备份不含 token 或 SSH 私钥

## v2.5.10-fa.5

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### ✨ 新增功能

- macOS 新增「OpenP2P」页：由 CVR 托管 openp2p 账号与 mihomo 节点，token/密钥不进入配置和备份

### 🚀 优化改进

- 自动订阅更新合并为一次组合生成/内核应用，减少重复重载
- 组合刷新状态、批量模式边界和刷新时间显示更稳定
- 将组合逻辑隔离到独立模块，降低后续同步上游时的冲突面

## v2.5.10-fa.4

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### ✨ 新增功能

- 组合卡片和详情显示最近刷新时间（相对时间，悬停可看完整时间）

### 🚀 优化改进

- 单个成员订阅的自动更新会合并为一次组合重建和一次内核应用，避免多成员同时到期时重复重载
- 自动更新只刷新成员文件，组合由 single-flight 防抖 materializer 统一生成

## v2.5.10-fa.3

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### ✨ 新增功能

- 组合订阅支持完整手动刷新：先更新组合内全部远端订阅，再重新生成并应用组合
- 组合详情和卡片菜单始终提供刷新入口，不再只在 stale 时显示

### 🚀 优化改进

- 远端成员逐个更新；单个成员失败不阻塞其余成员，并提示失败数量
- 完整刷新只做一次最终生成和应用，避免多成员重复重载内核

## v2.5.10-fa.2

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### ✨ 新增功能

- 新增「组合订阅」：多选订阅后生成一个可单选的普通本地配置，成员顺序即合并顺序，成员更新会自动刷新
- 旧的合并选择会在启动时迁移为「组合订阅」，不再保留隐藏的全局合并状态

### 🚀 优化改进

- 组合订阅使用单文件覆盖式更新，不增加订阅列表条目；删除组合不会删除原订阅

## v2.5.10-fa.1

> [!IMPORTANT]
> 这是基于上游 v2.5.10 的个人 fork 版本。

### 🚀 优化改进

- 在 v2.5.10 新架构上重做多订阅合并：订阅管理页可选择、排序并应用多份配置，冲突集中展示
- 随应用打包的 alpha 内核继续使用本 fork 的发布资产，升级逻辑不再因 rolling tag 被静默跳过
- Linux 暂只发布 DEB：当前 Tauri RPM bundler 不接受 `-fa.N` 版本号，避免发布不可安装的 RPM

## v2.6.0

- **Mihomo 内核升级至 v1.19.35**

<details>
<summary><strong> 🐞 修复问题 </strong></summary>

- 修复「外部控制器」复制成功的提示一闪而过
- 修复订阅的规则、代理组、节点编辑器快速连续操作时条目可能重复或错位
- 修复订阅切换期间离开页面后，最后选择的订阅可能未生效
- 修复检测更新后又发布新版时，应用内更新失败
- 修复关闭「自动检查更新」后，手动检查更新时弹窗空白
- 修复订阅响应过大导致内存占用过高，限制单次下载为 4 MiB
- 修复服务端文件名无效时导入的订阅名称为空
- 修复全局模式默认停在 `DIRECT` 或 `REJECT` 导致流量未经代理，现自动切换到第一个策略组
- 修复订阅中未加引号的 REALITY `short-id`（如 `1234e123`）被误读为数字，导致订阅无法启用
- 修复订阅中唯一的代理组名为 `GLOBAL` 或没有代理组时，规则模式下代理页面显示「未获取到代理信息」
- 修复窗口较窄时，首页「当前节点」卡片中过长的节点名把延迟标签挤出卡片
- 修复断开链式代理时清空已选节点，导致再次连接需要重新选择
- 修复「连接」页表格排序时表头换行、标题位置跳动
- 修复「TUN 设置」未手动保存时，界面显示的默认 MTU 1500 未生效
- 修复连接详情较窄时操作按钮偏离右侧
- 修复「链式代理」节点列表按名称排序，未保持订阅中的节点顺序
- 修复规则模式下 Muse AI 解锁检测显示错误的出口地区
- 修复使用系统代理或本地代理认证时首页 IP 信息显示直连地址或报错
- 修复打开「链式代理」时自动对全部节点发起延迟测试

**🖥️ Windows**

- 修复 Windows 普通用户因权限不足无法开启「开机自启」

**🍎 macOS**

- 修复 macOS TUN 模式下原有 DNS 被清除、关闭后 DNS 未恢复及联网后设置未生效
- 修复 macOS 断网时误报代理已回退直连，恢复联网后自动重试系统代理
- 修复 macOS 切换主题后标题栏保留原有深浅色

**🐧 Linux**

- 修复 Linux OpenRC 环境下服务安装失败
- 修复 Linux 左键点击托盘图标时无法唤回主窗口

</details>

<details>
<summary><strong> ✨ 新增功能 </strong></summary>

- 新增连接页面按网络协议（TCP/UDP）筛选连接
- 新增从连接详情设置域名、进程或源／目标 IP 规则，支持识别主域、匹配子域、自定义 IP 网段及修改已有规则
- 新增规则模式下在规则流量未经过的代理组选节点时，自动将首个包含该组的 `select` 代理组切换到该组，可在「杂项设置」关闭

</details>

<details>
<summary><strong> 🚀 优化改进 </strong></summary>

- 优化设置页打开时的开销：布局设置弹窗首次打开时才加载图标
- 优化连接、规则和日志筛选：切换页面后保留过滤条件
- 优化全局模式代理列表：仅显示 `GLOBAL` 节点，选中其中的策略组时才显示该组
- 优化设置页开关和选项所在行的鼠标悬停高亮，便于对应说明与控件
- 优化首页「当前节点」卡片：按规则指向的代理组逐级显示和切换实际生效的节点，选中后下拉菜单自动收起
- 优化延迟测试：节点超时后自动重测一次再显示结果，减少网络波动造成的误报

**🖥️ Windows**

- 优化 Windows 升级安装时自动重装已安装的服务并保留启停设置，重装失败时提示

**🍎 macOS**

- 优化 macOS TUN 模式的系统 DNS，增加阿里和 Cloudflare 地址

</details>
