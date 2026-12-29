# Codex Minibar — zh-CN
# Full Fluent catalog; parameters and technical names remain unchanged.

luna-reserve = Luna 储备额度

on-pace = 进度正常

delta-in-deficit = 超出进度 { $delta }%

delta-in-reserve = 余量 { $delta }%

msg-5-hour-limit-started = 5 小时额度已开始

msg-5-hour-limit-reset-and-activated = 5 小时额度已重置并激活

msg-5-hour-limit-reset = 5 小时额度已重置

weekly-limit-reset = 每周额度已重置

name-5-hour = { $name } · 5 小时

label-limit-is-low = { $label } 剩余额度不足

expired-at-time = 已于 { $time } 到期

expired-at-time-6c39ff = 已于 { $time } { $v0 } 到期

never = 从不

unlimited = 无限制

unavailable = 不可用

days-d-hours-h = { $days }天 { $hours }小时

days-d = { $days }天

hours-h-minutes-m = { $hours }小时 { $minutes }分钟

hours-h = { $hours }小时

minutes-m = { $minutes }分钟

waiting-for-first-update = 等待首次更新

just-now = 刚刚

seconds-seconds-ago = { $seconds } 秒前

minutes-ago = { $v0 } 分钟前

updated-elapsed = 更新于 { $elapsed }

the-request-timed-out-try-refreshing-again = 请求超时。请重新刷新。

the-secure-connection-could-not-be-verified-see-log-for-details = 无法验证安全连接。详情请查看日志。

the-provider-closed-the-connection-try-refreshing-again = 提供商已关闭连接。请重新刷新。

the-provider-s-address-could-not-be-resolved-check-your-connectio = 无法解析提供商地址。请检查网络连接。

could-not-connect-to-the-provider-check-your-connection-and-try-a = 无法连接到提供商。请检查网络连接后重试。

the-management-key-was-rejected-update-it-in-settings = 管理密钥被拒绝。请在设置中更新。

authentication-failed-sign-in-again-or-update-the-provider-key = 身份验证失败。请重新登录或更新提供商密钥。

access-denied-by-the-provider-http-403 = 提供商拒绝访问（HTTP 403）。

too-many-requests-wait-a-few-minutes-before-refreshing-again = 请求过多。请等待几分钟后再刷新。

the-provider-is-temporarily-unavailable-try-again-later = 提供商暂时不可用。请稍后重试。

the-provider-rejected-the-request-see-log-for-details = 提供商拒绝了请求。详情请查看日志。

the-requested-resource-was-not-found-see-log-for-details = 未找到请求的资源。详情请查看日志。

the-provider-returned-an-unexpected-response-try-refreshing-again = 提供商返回了异常响应。请重新刷新。

the-request-failed-see-log-for-details = 请求失败。详情请查看日志。

input = 输入

cache = 缓存

output = 输出

input-uncached = 输入（未缓存）

cached-input = 缓存输入

value-partially-priced = { $value }（部分已计价）

could-not-load-model-data-error = 无法加载模型数据：{ $error }

usage-activity = 用量活动

waiting-for-cursor-s-usage-export-refresh-to-retry = 等待 Cursor 导出用量。请刷新以重试。
grok-build-waiting-for-export = 等待 Grok Build 导出用量。请刷新以重试。

model-data-unavailable = 模型数据不可用

loading-models = 正在加载模型…

no-model-data = 暂无模型数据

no-usage-data = 暂无用量数据

no-series-selected = 未选择数据系列

no-tokens-in-this-period = 此期间没有 { $v0 } 的 token

loading-model-breakdown = 正在加载模型明细

group-tokens-or-cost-by-model = 按模型分组 token 或费用

model = 模型

# src/ui/popup_window/ui/usage.rs
project = 项目

# src/usage/overview.rs
unknown-project = 未知项目
active-threads = 运行中的线程
no-active-threads = 没有运行中的线程
checking-threads = 正在查找运行中的线程…

# src/ui/popup_window/ui/usage.rs
no-project-usage = 此期间没有项目数据

tokens = Token

cost = 费用

no-cost-data-for-this-period = 此期间暂无费用数据

no-token-data-for-this-period = 此期间暂无 token 数据

daily-cost-in-usd = 每日费用（USD）

daily-token-volume = 每日 token 数量

of-total-models-scroll-for-more = 第 { $v0 }–{ $v1 } 个，共 { $total } 个模型 · 滚动查看更多

cost-usd-by-model = 各模型费用（USD）

tokens-by-model = 各模型 token 数量

today = 今天

last-period-days = 最近 { $period } 天

no-data = 暂无数据

loading-usage-statistics = 正在加载用量统计…

available-balance = 可用余额

resets-in = 距重置还有

session-not-started = 尚未开始

expires-in = 距到期还有

usage = 用量：

remove-key = 移除密钥

msg-1-banked-reset = 1 次已储备重置

count-banked-resets = { $count } 次重置

available-to-use = 可用

no-expiration-date = 无到期日期

banked-reset = 已储备重置 { $v0 }

codex-limits = Codex 额度

open-announcement-source = 打开公告来源

source-not-provided = 未提供来源

tibo-reset = Tibo Reset™

home = 首页

usage-0bb186 = 用量

settings = 设置

install-update = 安装更新

refreshing-limits-and-usage = 正在刷新额度和用量…

updated = 已更新{ " " }

refresh-last-updated-relative = 刷新 · 上次更新于 { $relative }
refresh-provider = 刷新 { $provider }

# src/ui/popup_window/ui/footer.rs
popup-pin = 置顶固定并保持打开
popup-unpin = 取消固定并在失去焦点时关闭

edit-home = 编辑主页
home-card-layout = 布局
home-card-layout-cards = 卡片
home-card-layout-lines = 行
home-card-layout-rings = 圆环
home-card-layout-tiles = 磁贴
home-card-layout-classic = 经典
drag-to-reorder = 拖动以重新排序

drop-here = 拖放到此处

usage-stats = 用量统计

loading-usage = 正在加载用量…

update-failed = 更新失败

something-went-wrong = 出现了问题

no-providers-enabled = 未启用任何提供商

turn-one-on-in-settings-providers = 请在设置 > 提供商中启用一个。

sign-in-again-to-keep-limits-updating = 请重新登录以继续更新额度。

sign-in-again = 重新登录

total = 总计

enable-a-provider-in-settings-and-include-it-in-usage-stats-to-se = 在设置中启用提供商并将其纳入用量统计，以查看本地 API 用量。

hourly-cost = 每小时费用

hourly-processed-tokens = 每小时处理的 token

no-activity-in-this-range = 此范围内暂无活动

day = 天

breakdown = 明细

totals = 总计

processed-tokens = 已处理 token

uncached-input = 未缓存输入

cache-savings = 缓存节省

share = 占比

hour = 小时

sat = 周六

sun = 周日

msg-5h-session = 5 小时会话

weekly = 每周

cursor-models = Cursor 模型

other-models = 其他模型

all-models = 所有模型

grok-bot = Grok Bot

monthly = 每月

spending-limit = 支出上限

gemini = Gemini

claude-gpt = Claude + GPT

# src/providers/registry.rs
gemini-5h = Gemini 5 小时

# src/providers/registry.rs
gemini-weekly = Gemini 每周

# src/providers/registry.rs
claude-gpt-5h = Claude + GPT 5 小时

# src/providers/registry.rs
claude-gpt-weekly = Claude + GPT 每周

credits = 积分

monthly-credits = 每月积分

codex = Codex

claude = Claude

cursor = Cursor

opencode-zen = OpenCode Zen

opencode-go = OpenCode Go

openrouter = OpenRouter

antigravity = Antigravity

grok = Grok

kiro = Kiro

banked-resets = 已储备重置

usage-stats-7b9e1a = 用量统计

spending = 支出

separate-tabs = 独立标签页

grouped-switcher = 分组，切换账户

grouped-all-accounts = 分组，显示所有账户

openrouter-account = OpenRouter 账户

yesterday = 昨天

history-retention-must-be-between-1-and-365-days = 历史保留时间必须为 1 至 365 天

session-low-usage-threshold-must-be-between-1-and-99-percent = 会话低用量阈值必须为 1% 至 99%

weekly-low-usage-threshold-must-be-between-1-and-99-percent = 每周低用量阈值必须为 1% 至 99%

check-github-for-a-new-version = 在 GitHub 检查新版本

checking-for-updates = 正在检查更新…

you-re-up-to-date = 已是最新版本

update-available = 更新 { $v0 } 可用

installing-update = 正在安装更新…

couldn-t-check-for-updates = 无法检查更新

version = 版本 { $v0 }

about-tagline = 免费开源的小工具，在 Windows 托盘中查看 AI 订阅的用量额度、重置和花费。

a-new-release-is-ready-to-install = 新版本已准备好安装。

what-s-new = 更新内容

update = 更新

check-for-updates = 检查更新

check-for-updates-on-startup = 启动时检查更新

notify-when-a-new-version-is-found = 发现新版本时通知

github = GitHub

source-code = 源代码

releases = 版本发布

see-what-s-new = 查看更新内容

report-an-issue = 报告问题

found-a-bug = 发现了错误？

author = 作者

updates = 更新

resources = 资源

mon = 周一

tue = 周二

wed = 周三

thu = 周四

fri = 周五

every-day = 每天

weekdays = 工作日

weekends = 周末

no-days = 未选择日期

start-5-hour-sessions-automatically = 自动开始 5 小时会话

starts-a-new-session-as-soon-as-a-window-is-available-instead-of = 额度窗口可用时立即开始新会话，无需等待首次请求。每个账户使用各自的登录信息。

add-codex-or-claude-in-providers-first = 请先在提供商中添加 Codex 或 Claude。

off-in-providers = 已在提供商中关闭

quiet-periods = 暂停时段

don-t-auto-start-sessions-during-these-times = 在这些时段内不自动开始会话。

add = 添加

all-day = 全天

from = 从

until = 至

scheduled-activations = 定时激活

start-a-5-hour-session-at-a-set-time = 在指定时间开始 5 小时会话。

time = 时间

turn-on-codex-or-claude-in-providers-first-with-a-config-folder-l = 请先在提供商中启用 Codex、Claude 或 Antigravity。

no-quiet-periods-yet = 尚未设置暂停时段。

no-scheduled-activations-yet = 尚未设置定时激活。

unknown-provider = 未知提供商

remove-quiet-period = 移除暂停时段

remove-activation = 移除激活

provider = 提供商

days = 日期

export-settings = 导出设置

save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = 将所有设置保存为 .toml 文件。已保存的密钥保留在 Windows 用户存储中。

export = 导出

import-settings = 导入设置

replace-the-current-settings-with-a-previously-exported-file = 使用之前导出的文件替换当前设置。

import = 导入

clear-usage-data = 清除用量数据

delete-the-collected-usage-history-it-is-rebuilt-from-local-provi = 删除已收集的用量历史。下次扫描时会从提供商本地日志中重新构建。

clear = 清除

usage-data-clear-failed = 清除用量数据失败

the-background-worker-is-unavailable = 后台工作进程不可用。

usage-data-cleared = 用量数据已清除。

reset-all-settings = 重置所有设置

restore-every-default-and-start-the-welcome-flow-again = 恢复所有默认设置并重新开始欢迎流程。

reset = 重置

backup = 备份

data = 数据

rendering = 渲染

software-rendering = 软件渲染

software-rendering-description = 使用 CPU 而不是显卡绘制窗口。在游戏占满 GPU 时可能有帮助；动画可能不够流畅。

settings-exported = 设置已导出。

settings-export-failed = 导出设置失败

settings-imported = 设置已导入。

settings-import-failed = 导入设置失败

settings-reset-failed = 重置设置失败

reset-all-settings-bbfe66 = 重置所有设置？

every-setting-returns-to-its-default-and-the-welcome-flow-opens-a = 所有设置将恢复默认值并重新打开欢迎流程。已保存的密钥和用量数据会保留。

cancel = 取消

windows = Windows

light = 浅色

dark = 深色

color-theme = 颜色主题

applies-to-settings-the-popup-and-its-tray-menu = 应用于设置、弹出窗口及其托盘菜单。

accent-color = 强调色

windows-follows-your-system-accent = Windows 选项跟随系统强调色。


font = 字体

any-font-installed-on-this-pc = 此电脑上安装的任意字体。
no-matching-fonts = 没有匹配的字体

windows-default = Windows 默认




monochrome = 单色

time-format = 时间格式

msg-12-hour = 12 小时制

msg-24-hour = 24 小时制

popup-background = 弹出窗口背景
popup-theme = 弹出窗口主题
popup-theme-description = 仅更改弹出窗口。设置窗口保持 Windows 外观。
popup-theme-fluent = Fluent
popup-theme-vercel = Vercel
popup-theme-built-in = 内置
popup-theme-vscode = VS Code 主题
vscode-themes = VS Code 主题
vscode-themes-description = 在弹出窗口中使用 Visual Studio Code 颜色主题：浏览 Open VSX，或导入 .vsix 或 .json 主题文件。
import-theme = 导入主题
importing-theme = 正在导入…
remove-theme = 删除主题
browse-open-vsx = 浏览 Open VSX
browse-open-vsx-description = 从 open-vsx.org 查找并安装颜色主题
search-color-themes = 搜索颜色主题
open-vsx-search = 搜索
open-vsx-browse = 浏览
open-vsx-searching = 正在搜索…
no-themes-found = 未找到颜色主题
open-vsx-load-failed = 无法从 Open VSX 加载主题
open-vsx-retry = 重试
open-vsx-preview-loading = 正在加载预览…
open-vsx-preview-hint = 点击主题即可在弹出窗口中预览。“安装”会保留整个主题包；主题的下载按钮只保留该主题。
open-vsx-preview-empty = 此扩展不包含任何颜色主题
open-vsx-install = 安装
open-vsx-install-one = 仅安装此主题
open-vsx-installed = 已安装
open-vsx-installing = 正在安装…
theme-installed = 主题已安装
theme-install-failed = 无法安装主题
theme-remove-failed = 无法删除主题

acrylic = 亚克力

mica = 云母

solid = 纯色

bottom-bar-size = 底栏大小

comfortable = 宽松

compact = 紧凑

popup-corner-radius = 弹出窗口圆角半径
popup-borders = 边框
popup-borders-description = 选择为弹出窗口的哪些部分绘制轮廓
popup-card-borders = 卡片和控件
popup-window-border = 窗口边框
popup-theme-contrast = 对比度
popup-theme-contrast-description = 增强或减弱 VS Code 主题中文字和轮廓的对比
popup-theme-tint = 着色
popup-theme-tint-description = 主题背景覆盖 Mica 或 Acrylic 玻璃的程度

animation-effects = 动画效果

glide-transitions-in-the-popup-and-settings-windows-own-animation = 弹出窗口和设置中的平滑过渡。也遵循 Windows 的动画设置。

popup = 弹出窗口

motion = 动效

blue = 蓝色

purple = 紫色

pink = 粉色

red = 红色

orange = 橙色

green = 绿色

teal = 青色

show-edit-button = 在底部栏显示编辑按钮
show-edit-button-description = 编辑模式会在主页上显示拖动手柄，以便重新排列小组件。从这里开始编辑可让底部栏保持简洁。
start-editing = 开始编辑

use-two-columns = 使用双列

several-accounts-of-one-provider = 同一提供商的多个账户
follow-t3-code-accounts = 自动添加 T3 Code 账户
follow-t3-code-accounts-description = 你在 T3 Code 中登录的每个 Antigravity 账户都会在这里获得一个与 T3 Code 中同名的实例。

separate-tabs-gives-every-instance-its-own-tab-grouped-shows-one = 独立标签页为每个实例提供一个标签页。分组模式为每个提供商显示一个标签页，可切换账户或堆叠显示所有账户。

use-monochrome-icons = 使用单色图标

draw-provider-marks-in-the-popup-without-brand-colors = 在弹出窗口中显示不带品牌颜色的提供商图标。

show-used-instead-of-remaining = 显示已用而非剩余

show-usage-in-values-when-possible = 显示用量数值（如可用）

adds-exact-used-limit-amounts-next-to-percentages-when-a-provider = 提供商返回具体数值时，在百分比旁显示已用量和总额度。

show-usage-pace = 显示用量进度

marks-whether-you-re-burning-quota-faster-or-slower-than-an-even = 标记额度消耗速度是否快于或慢于均匀进度。



show-account-name = 显示账户名称

show-on-home-tab = 在首页标签页显示

layout = 布局

donut = 环形图

cards = 卡片

tabs = 标签页
enable-active-threads = 跟踪运行中的线程
active-threads-description = 弹窗打开时，显示已纳入用量统计的提供商的活动。
show-active-threads-tab = 在底栏显示
active-threads-tab-description = 也可点击提供商旁的活动指示器打开列表。
hide-empty-threads-tab = 没有运行中的线程时隐藏标签页
active-threads-tab-disabled = 请先启用在底栏显示标签页的选项。
active-threads-disabled = 请先启用线程跟踪。

usage-widget = 用量组件

card = 卡片

tab = 标签页

popup-cards = 弹出窗口卡片

choose-which-cards-this-account-shows-on-home-and-on-its-own-tab = 选择此账户在首页及自身标签页中显示的卡片。

choose-which-cards-this-account-shows-on-its-own-tab-turn-on-show = 选择此账户在自身标签页显示的卡片。启用“在首页显示”以选择首页卡片。

msg-30-seconds = 30 秒

msg-1-minute = 1 分钟

msg-2-minutes = 2 分钟

msg-5-minutes = 5 分钟

msg-10-minutes = 10 分钟

msg-15-minutes = 15 分钟

msg-30-minutes = 30 分钟

msg-45-minutes = 45 分钟

msg-60-minutes = 60 分钟

start-with-windows = 随 Windows 启动

open-codex-minibar-in-the-tray-when-you-sign-in = 登录 Windows 时在托盘中打开 Codex Minibar。

refresh-interval = 刷新间隔

how-often-this-instance-s-quotas-are-read = 读取此实例额度的频率。较长的间隔可避免触发提供商的请求频率限制。

enable-usage-stats = 启用用量统计

scan-local-provider-history-for-the-usage-tab-and-cost-totals = 扫描提供商本地历史，用于用量标签页和总费用统计。

collection-period = 收集间隔

how-often-local-provider-history-is-scanned = 扫描提供商本地历史的频率。

check-for-confirmed-tibo-resets = 检查已确认的 Tibo 重置

reads-the-app-s-public-github-feed-and-keeps-the-latest-announcem = 读取应用的 GitHub 公开信息源并缓存最新公告。

notify-when-new-reset-info-arrives = 收到新的重置信息时通知

shows-a-notification-when-the-feed-reports-a-possible-reset-never = 信息源报告可能重置时显示通知，不在重置时间通知。

check-every = 检查间隔

the-feed-is-also-checked-immediately-when-the-app-starts-or-this = 启动应用或启用此选项时也会立即检查信息源。

msg-1-hour = 1 小时

msg-3-hours = 3 小时

# src/ui/settings_window/general.rs
msg-2-hours = 2 小时

# src/ui/settings_window/general.rs
msg-5-hours = 5 小时

msg-6-hours = 6 小时

msg-12-hours = 12 小时

msg-24-hours = 24 小时

tibo-resets = Tibo Resets™

enable-a-provider-in-the-providers-tab-to-include-it-here = 在提供商标签页中启用提供商以将其纳入此处。

add-a-management-key = 添加管理密钥

usage-statistics-are-off-on-this-provider-s-page = 此提供商页面中的用量统计已关闭

included-providers = 纳入的提供商

choose-which-accounts-count-toward-this-machine-s-usage-tab-and-h = 选择计入此电脑用量标签页和首页总计的账户。排除的账户仍继续收集数据，并在自身页面显示用量。

download-the-latest-stream-deck-companion-from-github-and-open-it = 从 GitHub 下载最新的 Stream Deck 配套插件并打开安装程序。

downloading-the-latest-stream-deck-companion-from-github = 正在从 GitHub 下载最新的 Stream Deck 配套插件…

opening-the-stream-deck-installer = 正在打开 Stream Deck 安装程序…

the-installer-is-open-finish-the-installation-in-stream-deck = 安装程序已打开。请在 Stream Deck 中完成安装。

the-plugin-could-not-be-downloaded-or-opened-try-again = 无法下载或打开插件。请重试。

downloading = 正在下载…

opening = 正在打开…

install-plugin = 安装插件

stream-deck-companion = Stream Deck 配套插件

check-your-connection-then-try-again = 请检查网络连接后重试。

on = 开启

off = 关闭

more-options = 更多选项

custom-color = 自定义颜色

run-troubleshoot-with-ai = 使用 AI 排查问题

let-an-installed-ai-cli-read-the-log-and-investigate-a-problem = 让已安装的 AI CLI 读取日志并排查问题。

choose-tool = 选择工具

application-log = 应用日志

log-txt-in-the-app-data-folder = 应用数据文件夹中的 log.txt。

open-log-txt = 打开 log.txt

could-not-open-log-txt = 无法打开 log.txt

open-logs-folder = 打开日志文件夹

could-not-open-logs-folder = 无法打开日志文件夹

no-log-events-yet = 日志中尚无事件。

live-tail = 实时跟踪

no-supported-ai-tool-found = 未找到支持的 AI 工具

install-codex-or-claude-code-and-make-it-available-to-minibar = 安装 Codex 或 Claude Code，并使 Minibar 能够访问。

general = 常规

appearance = 外观

providers = 提供商

customize = 自定义

limit-activation = 额度激活

tray = 托盘

notifications = 通知

advanced = 高级

log = 日志

integrations = 集成

about-updates = 关于与更新

successful-activations = 激活成功

failed-activations = 激活失败

when-limits-reset = 额度重置时

when-5-hour-remaining-hits = 5 小时剩余额度降至 { $v0 }% 时

when-weekly-remaining-hits = 每周剩余额度降至 { $v0 }% 时

low-usage = 低用量

shows-a-notification-once-per-window-when-the-remaining-share-dro = 每个额度窗口内，剩余比例降至阈值时通知一次。

threshold = 阈值

found-in-opencode-auth-or-local-history = 已在 OpenCode 身份验证或本地历史中找到。

not-found-turn-it-on-if-it-s-set-up-elsewhere = 未找到。如果已在其他位置配置，请启用。

account-credentials-are-already-set = 账户凭据已配置。

optional-add-accounts-later-in-providers = 可选。稍后可在提供商中添加账户。

found-an-official-agy-sign-in-on-this-pc = 已在此电脑找到官方 agy 登录信息。

not-found-sign-in-with-agy-before-enabling-it = 未找到。请先使用 agy 登录再启用。

found-an-official-grok-cli-sign-in-on-this-pc = 已在此电脑找到官方 Grok CLI 登录信息。

not-found-run-grok-login-before-enabling-it = 未找到。请先运行 grok login 再启用。

# src/ui/settings_window/onboarding.rs
found-an-official-command-code-cli-sign-in-on-this-pc = 已在此电脑找到官方 Command Code CLI 登录信息。

# src/ui/settings_window/onboarding.rs
not-found-run-cmdc-login-before-enabling-it = 未找到。请先运行 cmdc login 再启用。

found-kiro-ide-kiro-crew-or-a-signed-in-kiro-cli = 已找到 Kiro IDE、Kiro Crew 或已登录的 Kiro CLI。

not-found-install-kiro-ide-or-kiro-crew-or-sign-in-to-kiro-cli = 未找到。请安装 Kiro IDE 或 Kiro Crew，或登录 Kiro CLI。

found-on-this-pc = 已在此电脑找到。

not-found-turn-it-on-if-it-s-installed-somewhere-else = 未找到。如果已安装在其他位置，请启用。

setup-could-not-be-saved = 无法保存初始设置

detected = 已检测到

starts-a-new-codex-or-claude-session-as-soon-as-a-window-is-avail = 额度窗口可用时立即开始新的 Codex、Claude 或 Antigravity (Gemini) 会话，无需等待首次请求。

collect-usage-data = 收集用量数据

scans-local-provider-history-for-usage-stats = 扫描提供商本地历史以统计用量。

startup = 启动

features = 功能

customization = 自定义

when-a-new-version-is-found = 发现新版本时

activity = 活动

choose-providers = 选择提供商
choose-a-theme = 选择主题
theme-step-description = 为设置和弹出窗口选择颜色。弹出窗口会即时显示每个选择。

we-turned-on-the-providers-found-on-this-pc-you-can-change-this-l = 已启用此电脑上找到的提供商。稍后可以更改。

general-settings = 常规设置

you-can-change-these-later-in-settings = 稍后可在设置中更改。

turn-off-anything-you-don-t-want-to-hear-about-you-can-change-the = 关闭不想收到的通知。稍后可在设置中更改。

back = 返回

continue = 继续

done = 完成

details = 详情

added = 已添加

reads-the-session-and-weekly-limits-of-a-claude-subscription-with = 无需 Claude Code 登录即可读取 Claude 订阅的会话和每周额度。

msg-1-open-claude-in-a-separate-browser-profile-or-private-window-sig = 1. 在独立浏览器配置文件或隐私窗口中打开 Claude。登录要跟踪的账户，并在 Claude 设置中确认其邮箱。

open-claude-ai = 打开 claude.ai

msg-2-in-chrome-or-edge-press-f12-open-application-storage-cookies-an = 2. 在 Chrome 或 Edge 中按 F12。打开 Application > Storage > Cookies，然后选择 https://claude.ai。

msg-3-find-sessionkey-copy-its-value-not-its-name-or-the-whole-cookie = 3. 找到 sessionKey。复制其 Value，而非名称或整张 Cookie 表，然后粘贴到上方字段。

how-to-view-cookies-in-chrome = 如何在 Chrome 中查看 Cookie

a-cookie-header-containing-sessionkey-also-works-when-the-session = 包含 sessionKey 的 Cookie 请求头也可使用。会话到期后，请在此粘贴新的值。

use-the-access-token-from-a-claude-code-subscription-login-miniba = 使用 Claude Code 订阅登录的访问令牌。Minibar 无法刷新粘贴的令牌；尽可能使用来源：配置文件夹。

copy-only-claudeaioauth-accesstoken-starts-with-sk-ant-oat-from-t = 仅从该登录的 .credentials.json 中复制 claudeAiOauth.accessToken（以 sk-ant-oat 开头），不带引号。不要使用 claude setup-token：它可能没有用量访问权限。

claude-code-log-in-with-multiple-accounts = Claude Code：使用多个账户登录

requires-a-claude-subscription-login-with-usage-access-api-keys-a = 需要具有用量访问权限的 Claude 订阅登录。API 密钥和 Admin API 密钥不显示订阅额度。

this-provider = 此提供商

track-another-account-or-a-provider-minibar-has-not-shown-yet = 跟踪其他账户或 Minibar 尚未显示的提供商。

e-g-work = 例如：工作

name = 名称

shown-on-its-tab-home-card-tray-and-notifications = 显示在其标签页、首页卡片、托盘和通知中。

badge = 标记

auto = 自动

badge-color = 标记颜色

up-to-three-letters-empty-uses-the-name-s-initials-badges-show-wh = 最多三个字母；留空则使用名称首字母。提供商启用多个实例时显示标记。

add-provider = 添加提供商

next = 下一步

minibar-stops-reading-name-and-forgets-its-saved-keys-schedules-t = Minibar 将停止读取 { $name } 并清除其已保存的密钥、定时计划、托盘指示器和首页位置。{ $v0 }

its-config-folder-stays-on-disk = { " " }其配置文件夹会保留在磁盘上。

delete-name = 删除 { $name }？

delete = 删除

finish-signing-in-in-your-browser-cancel-stops-this-login = 请在浏览器中完成登录。取消将终止此次登录。

runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = 为 { $name } 运行 Claude Code 自身的登录，将其配置文件夹设为 CLAUDE_CONFIG_DIR。登录信息保留在该文件夹，由 Claude Code 自动续期。需要原生 Windows Claude Code。

runs-codex-s-own-login-for-name-with-its-config-folder-as-codex-h = 为 { $name } 运行 Codex 自身的登录，将其配置文件夹设为 CODEX_HOME。登录信息保留在该文件夹，由 Codex 自动续期。需要原生 Codex CLI 或桌面应用。

sign-in-to-name = 登录 { $name }

sign-in = 登录

for = 用于 { $v0 }。

browser-session = 浏览器会话

oauth-token = OAuth 令牌

session-key = 会话密钥

paste-the-sessionkey-value = 粘贴 sessionKey 的值

oauth-access-token = OAuth 访问令牌

the-saved-credential-is-replaced-only-after-the-new-one-passes-th = 新凭据通过验证后才会替换已保存的凭据。

claude-credential = Claude 凭据

check-and-save = 验证并保存

key-name-optional = 密钥名称（可选）

e-g-personal = 例如：个人

leave-blank-to-use-the-name-from-openrouter = 留空以使用 OpenRouter 中的名称。

minibar-checks-the-key-with-openrouter-before-saving-it = Minibar 会在保存前向 OpenRouter 验证密钥。

replace-api-key = 替换 API 密钥

add-api-key = 添加 API 密钥

management-key = 管理密钥

create-one-under-settings-management-keys-on-openrouter-ai = 在 openrouter.ai 的 Settings → Management keys 中创建。

replace-management-key = 替换管理密钥

add-management-key = 添加管理密钥

key-name = 密钥名称

rename-key = 重命名密钥

save = 保存

this-key = 此密钥

minibar-stops-tracking-hint-the-key-keeps-working-on-openrouter = Minibar 将停止跟踪 { $hint }。密钥仍可在 OpenRouter 中使用。

remove-api-key = 移除 API 密钥？

remove = 移除

minibar-stops-showing-credit-balance-and-usage-history-for-the-ke = Minibar 将停止显示 { $v0 } 的积分余额和用量历史。密钥仍可在 OpenRouter 中使用。

remove-management-key = 移除管理密钥？

saved-in-windows-user-storage-never-in-the-settings-file = 保存在 Windows 用户存储中，不会写入设置文件。

save-key = 保存密钥

minibar-forgets-the-saved-key-of-it-keeps-working-with-opencode = Minibar 将清除 { $v0 } 的已保存密钥。该密钥仍可用于 OpenCode。

signing-in = 正在登录…

checking = 正在检查…

choose-a-provider = 请选择提供商。

reason-it-is-already-in-the-list = { $reason }。已在列表中。

added-name = 已添加 { $name }。

could-not-add-the-provider-error = 无法添加提供商：{ $error }

this-provider-no-longer-exists = 此提供商已不存在。

could-not-delete-the-provider-error = 无法删除提供商：{ $error }

paste-a-credential-first = 请先粘贴凭据。

credential-saved-in-windows-user-storage = 凭据已保存到 Windows 用户存储。

paste-a-key-first = 请先粘贴密钥。

this-account-no-longer-exists = 此账户已不存在。

api-key-saved-in-windows-user-storage = API 密钥已保存到 Windows 用户存储。

management-key-replaced = 管理密钥已替换。

management-key-added = 管理密钥已添加。

could-not-rename-the-key-error = 无法重命名密钥：{ $error }

api-key-renamed = API 密钥已重命名。

could-not-remove-the-key-error = 无法移除密钥：{ $error }

api-key-removed = API 密钥已移除。

management-key-removed = 管理密钥已移除。

could-not-save-the-key-error = 无法保存密钥：{ $error }

api-key-saved = API 密钥已保存。

switch-source-to-config-folder-to-sign-in = 将来源切换为配置文件夹以登录。

this-provider-has-no-config-folder = 此提供商没有配置文件夹。

another-instance-already-reads-this-config-folder-choose-a-differ = 其他实例已在读取此配置文件夹。请先选择其他文件夹。

this-provider-has-no-sign-in = 此提供商不支持登录。

signed-in-its-cli-keeps-the-login-fresh-in-its-config-folder = { $v0 } 已登录。其 CLI 会在配置文件夹中保持登录有效。

no-keys-yet = 尚无密钥

management-key-5c8cf2 = { " " }· 管理密钥

using-a-saved-credential = 正在使用已保存的凭据

paste-a-credential-under-account = 在账户下粘贴凭据

needs-an-api-key-or-opencode-sign-in = 需要 API 密钥或 OpenCode 登录

needs-an-api-key = 需要 API 密钥

not-found-set-its-folder-under-runtime = 未找到。请在运行环境中设置其文件夹。

using-a-saved-api-key = 正在使用已保存的 API 密钥

using-opencode-sign-in-or-local-history = 正在使用 OpenCode 登录或本地历史

reading-cli = 正在读取 { $cli }

reading-crew = 正在读取 { $crew }

reading-app = 正在读取 { $app }

checking-kiro-ide-kiro-crew-and-cli = 正在检查 Kiro IDE、Kiro Crew 和 CLI…

checking-installed-app-and-cli = 正在检查已安装的应用和 CLI…

checking-cli = 正在检查 CLI…

checking-installed-app = 正在检查已安装的应用…

no-providers-yet-add-one-to-start-reading-limits = 尚无提供商。添加一个以开始读取额度。

is-off-so-it-doesn-t-appear-in-the-minibar-or-tray-turn-it-on-to = { $v0 } 已关闭，因此不会出现在 Minibar 或托盘中。启用后开始读取用量。

replace-chatgpt-logo-with-codex = 将 ChatGPT 标志替换为 Codex
use-cursor-name = 将 Grok Build 显示为 Cursor
show-fable-inside-the-weekly-bar = 在每周进度条中显示 Fable
draws-the-fable-only-limit-as-a-colored-segment-of-the-weekly-bar = 将 Fable 专属限额显示为每周进度条中的彩色片段，而不是单独的卡片。

limits-only = 仅额度

delete-provider = 删除提供商

display-name = 显示名称

shown-on-popup-tabs-home-cards-the-tray-and-notifications = 显示在弹出窗口标签页、首页卡片、托盘和通知中。

up-to-three-letters-leave-empty-to-use-the-name-s-initials-shown = 最多三个字母。留空则使用名称首字母。提供商启用多个实例时显示。

auto-uses-a-neutral-plate-that-follows-the-theme = 自动使用跟随主题的中性背景。

show-on-home = 在首页显示

its-provider-tab-stays-available-when-hidden-from-home = 从首页隐藏后，其提供商标签页仍可使用。

credential = 凭据

signed-in-as-identity = 已登录为 { $identity }

saved-in-windows-user-storage = 已保存到 Windows 用户存储

paste-a-sessionkey-or-an-oauth-access-token = 粘贴 sessionKey 或 OAuth 访问令牌。

reads-limits-only-minibar-cannot-refresh-a-pasted-credential = 仅读取额度。Minibar 无法刷新粘贴的凭据。

replace-credential = 替换凭据

add-credential = 添加凭据

signed-in-account = 已登录的账户

not-signed-in-yet-or-no-limits-read-so-far = 尚未登录，或尚未读取到额度。

account = 账户

runtime = 运行环境

minibar-finds-these-automatically = { $v0 } Minibar 会自动查找这些项目。

in-use = 使用中

found = 已找到

copy-path = 复制路径

open-folder = 打开文件夹

path-copied = 路径已复制。

not-installed-or-installed-somewhere-minibar-doesn-t-look = 未安装，或安装在 Minibar 不会搜索的位置。

not-found = 未找到

choose-folder = 选择文件夹…

select-folder = 选择文件夹

choose-folder-1838a4 = 选择文件夹

only-needed-if-automatic-detection-misses-your-install = 仅在自动检测未找到安装时需要。

source = 来源

config-folder-reads-the-claude-code-login-in-claude-config-dir-ma = 配置文件夹读取 CLAUDE_CONFIG_DIR 中的 Claude Code 登录信息。手动凭据仅通过粘贴的凭据读取额度。

config-folder = 配置文件夹

manual = 手动

passed-to-the-cli-as-env-leave-empty-to-use = 作为 { $env } 传递给 CLI。留空以使用 { $v0 }。

the-standard-folder = 默认文件夹

a-folder-minibar-creates-for-this-instance = Minibar 为此实例创建的文件夹

other-already-reads-this-folder-two-instances-must-not-share-a-lo = { $other } 已在读取此文件夹。两个实例不能共用登录信息，否则用量会被重复计算。

automatic-activation = 自动激活

starts-this-account-s-5-hour-window-when-it-resets-using-its-own = 此账户的 5 小时额度重置后，使用其自身登录信息开启额度窗口。定时计划和暂停时段位于额度激活中。

usage-statistics = 用量统计

scans-this-instance-s-local-history-for-its-usage-card-turn-off-t = 扫描此实例的本地历史以生成用量卡片。关闭后完全停止收集。

opencode-sign-in-or-local-history = OpenCode 登录或本地历史

found-in-opencode-auth-environment-a-saved-key-or-local-history = 已在 OpenCode 身份验证、环境变量、已保存密钥或本地历史中找到。

nothing-found-in-opencode-auth-environment-or-local-history = 在 OpenCode 身份验证、环境变量或本地历史中未找到任何信息。

replace-key = 替换密钥

optional-only-needed-without-opencode-sign-in-on-this-pc = 可选。仅在此电脑未登录 OpenCode 时需要。

add-the-key-of-the-account-this-instance-tracks = 添加此实例所跟踪账户的密钥。

keys = 密钥

a-management-key-shows-credit-balance-and-usage-history-api-keys = 管理密钥显示积分余额和用量历史。API 密钥显示各密钥支出。

could-not-read-the-saved-key-reopen-this-page-to-retry = 无法读取已保存的密钥。请重新打开此页面以重试。

credit-balance-and-account-wide-usage-history = 积分余额和整个账户的用量历史

not-added-add-one-to-see-credit-balance-and-usage-history = 尚未添加。添加后可查看积分余额和用量历史。

last-updated = 上次更新于 { $v0 }，{ $v1 }

no-api-keys-yet-add-one-to-track-spend-per-key = 尚无 API 密钥。添加一个以跟踪各密钥支出。

key = 密钥

spend = 支出

limit = 上限

error-reopen-this-page-to-retry = { $error }。请重新打开此页面以重试。

could-not-read-key = 无法读取密钥

not-saved = 未保存

unnamed = 未命名

of-the-limit = { $v0 }，上限为 { $v1 }

no-spend-limit-key-spend-account-credits-purchased = 无支出上限。密钥支出：{ $v0 }。账户已购买积分：{ $v1 }。

none = 无

add-key = 添加密钥

openrouter-account-credentials-are-configured = OpenRouter 账户凭据已配置

saved-api-key = 已保存的 API 密钥

saved-credential = 已保存的凭据

opencode-auth-json-or-local-database = OpenCode auth.json 或本地数据库

that-doesn-t-look-like-an-openrouter-key-keys-start-with-sk-or = 这似乎不是 OpenRouter 密钥。密钥以 sk-or- 开头。

codex-cli-folder = Codex CLI 文件夹

claude-code-cli-folder = Claude Code CLI 文件夹

cursor-app-folder = Cursor 应用文件夹
grok-build-app-folder = Grok Build 应用文件夹

grok-cli-folder = Grok CLI 文件夹

# src/ui/settings_window/providers.rs
command-code-cli-folder = Command Code CLI 文件夹

kiro-ide-folder = Kiro IDE 文件夹

kiro-crew-app-path = Kiro Crew 应用路径

kiro-cli-folder = Kiro CLI 文件夹

reads-the-signed-in-codex-cli-or-desktop-app = 读取已登录的 Codex CLI 或桌面应用。

reads-your-existing-claude-code-login = 读取现有的 Claude Code 登录信息。

reads-the-signed-in-cursor-app-for-this-billing-cycle = 读取已登录 Cursor 应用在当前计费周期的数据。
grok-build-billing-description = 读取已登录 Grok Build 应用在当前计费周期的数据。

reads-zen-auth-and-local-opencode-history = 读取 Zen 身份验证和 OpenCode 本地历史。

reads-go-quota-windows-and-local-opencode-history = 读取 Go 额度窗口和 OpenCode 本地历史。

reads-api-key-usage-and-spend-limits-a-management-key-also-enable = 读取 API 密钥用量和支出上限。管理密钥还可用于查看用量历史和积分余额。

reads-subscription-quota-from-your-existing-official-agy-windows = 通过现有的官方 agy Windows 登录读取订阅额度。

reads-supergrok-subscription-credits-from-your-existing-official = 通过现有的官方 Grok CLI 登录读取 SuperGrok 订阅积分。

# src/ui/settings_window/providers.rs
reads-command-code-5h-weekly-and-monthly-credits-from-your-existin = 通过现有的官方 CLI 登录读取 Command Code 的 5 小时、每周和每月积分。

fetches-kiro-s-live-monthly-credits-with-its-shared-sign-in-recog = 通过 Kiro 共享登录获取实时每月积分；可识别 IDE、Crew 和 CLI 安装。

codex-desktop-app = Codex 桌面应用

codex-cli = Codex CLI

claude-desktop-app = Claude 桌面应用

claude-code-cli = Claude Code CLI

cursor-app = Cursor 应用
grok-build-app = Grok Build 应用

antigravity-app = Antigravity 应用
antigravity-profile-folder = Antigravity 配置文件夹
antigravity-default-profile = 留空以使用 agy 的默认登录，或选择已登录配置文件的 GEMINI_HOME。
antigravity-isolated-profile = 选择已登录的 T3 Code 配置文件，或将 GEMINI_HOME 设为此文件夹并在 SSH 模式下运行 agy acp --login。
antigravity-renewal-failed = Antigravity 配置文件会话已过期，agy 无法续期；请在 T3 Code 中打开此账户，或使用此配置文件运行 agy acp

grok-cli = Grok CLI

# src/ui/settings_window/providers.rs
command-code-cli = Command Code CLI

kiro-ide = Kiro IDE

kiro-crew = Kiro Crew

kiro-cli = Kiro CLI

supports-one-instance = { $v0 } 支持一个实例

numbers = 数字

progress-bars = 进度条

rings = 圆环

reset-time = 重置时间

countdown = 倒计时

status = 状态

fixed = 固定

app-accent = 应用强调色

percentages-as-digits = 以数字显示百分比

one-bar-per-indicator = 每个指示器一条进度条

nested-rings-one-per-indicator = 嵌套圆环，每个指示器一个

when-the-limit-resets = 额度重置时间

time-left-until-the-reset = 距重置的剩余时间

used = 已用

remaining = 剩余

app-icon = 应用图标

widget = 组件 { $v0 }

the-codex-minibar-icon = Codex Minibar 图标

style-no-indicators = { $style } · 无指示器

widget-removed = 组件已移除

undo = 撤销

tray-icon = 托盘图标

shows-the-app-icon = 显示应用图标。

add-widget = 添加组件

add-app-icon = 添加应用图标

move-up = 上移

move-down = 下移

edit = 编辑

duplicate = 复制

shows-the-codex-minibar-icon-in-the-notification-area-it-has-no-i = 在通知区域显示 Codex Minibar 图标。没有需要配置的指示器。

style = 样式

up-to-max-indicators-quotas-drawn-in-this-order-expand-one-to-cha = 最多 { $max_indicators } 个额度，按此顺序绘制。展开其中一个以修改。

indicators = 指示器

remove-widget = 移除组件

add-indicator = 添加指示器

unsupported = 不支持 { $v0 }

remove-indicator = 移除指示器

unsupported-bba2a8 = 不支持（{ $v0 }）

unavailable-0c5d75 = 不可用（{ $v0 }）

metric = 指标

show = 显示

color = 颜色

fixed-color = 固定颜色

troubleshooting-could-not-start = 无法开始排查问题

choose-which-installed-ai-tool-should-investigate-the-problem = 选择用于排查问题的已安装 AI 工具。

open-terminal = 打开终端

version-is-available = { $version } 可用

update-now = 立即更新

missing-a-provider = 缺少提供商？

ask-for-it-or-build-it-yourself = 申请添加或自行开发。

request-a-provider = 申请添加提供商

contribute-one = 贡献提供商

disabled = 已禁用

update-complete = 更新完成

now-running-version = 当前运行版本为 { $version }。

past-24h = 过去 24 小时

language = 语言

applies-immediately-to-every-app-window-and-notification-auto-fol = 立即应用于所有应用窗口和通知。自动跟随 Windows 显示语言。

auto-windows = 自动（Windows）

english = English

msg-russian = Русский

codex-minibar-settings = Codex Minibar 设置

welcome-to-codex-minibar = 欢迎使用 Codex Minibar

exit = 退出

update-available-67fd3a = 有可用更新

name-weekly = { $name } 每周

tokens-94e0b9 = { $v0 }：{ $v1 } 个 token

requests-priced = { $v0 } 次请求 · { $v1 } 次已计价

requests = { $v0 } 次请求

credits-338f52 = 积分

cloud-session-credits = 云会话积分

name-login-expires-in-days-left = { $name } 登录将在 { $days_left } 天后到期

name-error = { $name } 错误

sessions = { $v0 } 个会话

api-estimate = API 估算

start-to-end = { $start } 至 { $end }

to = { $v0 } 至 { $v1 }

share-1-of-other = 占 { $v0 } 的 { $share }% · { $other }

# application
excluded-other = 已排除 · { $other }

# application
exclude-from-usage-stats = 点击以从用量统计中排除

# application
include-in-usage-stats = 点击以计入用量统计

cost-885dc4 = 费用

tokens-339143 = token

sessions-0e5e29 = · { $v0 } 个会话

api-key = API 密钥

api-keys = API 密钥

name-deleted = 已删除 { $name }。

openrouter-api-key-no-longer-exists = OpenRouter API 密钥已不存在

openrouter-account-no-longer-exists = OpenRouter 账户已不存在

credit = { $v0 } 积分

agy-cli-folder = agy CLI 文件夹

folder-with-codex-exe-codex-cmd-or-codex-ps1-leave-empty-to-find = 包含 codex.exe、codex.cmd 或 codex.ps1 的文件夹。留空以自动查找。

folder-with-claude-exe-claude-cmd-or-claude-ps1-leave-empty-to-fi = 包含 claude.exe、claude.cmd 或 claude.ps1 的文件夹。留空以自动查找。

folder-with-cursor-exe-leave-empty-to-find-it-automatically-usage = 包含 Cursor.exe 的文件夹。留空以自动查找。用量仍来自已登录的配置文件。

folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = 包含 agy.exe、agy.cmd 或 agy.ps1 的文件夹。留空以自动查找。

folder-with-grok-exe-grok-cmd-or-grok-ps1-leave-empty-to-find-it = 包含 grok.exe、grok.cmd 或 grok.ps1 的文件夹。留空以自动查找。

# src/ui/settings_window/providers.rs
folder-with-cmdc-cmd-or-cmdc-ps1-leave-empty-to-find-it-automati = 包含 cmdc.cmd 或 cmdc.ps1 的文件夹。留空以自动查找。

folder-containing-kiro-exe-or-the-executable-itself-leave-empty-t = 包含 Kiro.exe 的文件夹或可执行文件本身。留空以自动查找。

folder-containing-kirocrew-exe-or-the-executable-itself-leave-emp = 包含 KiroCrew.exe 的文件夹或可执行文件本身。留空以自动检测当前用户和所有用户的安装。

folder-containing-kiro-cli-exe-or-the-executable-itself-leave-emp = 包含 kiro-cli.exe 的文件夹或可执行文件本身。留空以自动查找。

off-45080e = { $v0 }（已关闭）

each-widget-is-one-icon-in-the-notification-area-indicators-show = 每个组件是通知区域中的一个图标。指示器以数字、进度条、圆环或重置时钟显示提供商额度。

a-reset-clock-follows-one-quota = 重置时钟跟踪一个额度。

ai-tool = AI 工具

msg-7-days = 7 天

msg-30-days = 30 天

msg-90-days = 90 天

yellow = 黄色

custom = 自定义

not-available-for-manual-credentials-switch-source-to-config-fold = 手动凭据不可用。请将来源切换为配置文件夹。

opencode-s-local-history-is-tracked-by-the-first-opencode-instanc = OpenCode 本地历史由第一个 OpenCode 实例跟踪。

this-provider-has-no-local-usage-history = 此提供商没有本地用量历史。

this-provider-has-no-session-window-to-start = 此提供商没有可开启的会话窗口。

this-provider-does-not-use-a-config-folder = 此提供商不使用配置文件夹。

could-not-save-provider-settings-error-restoring-its-previous-cre = 无法保存提供商设置（{ $error }）；恢复先前凭据也失败（{ $rollback_error }）。

api-key-count = { $v0 } 个 API 密钥

widen-home-and-usage-drag-home-blocks-between-columns-provider-ta = 加宽首页和用量页面。可在列之间拖动首页区块；提供商标签页保持紧凑。

a-possible-codex-reset-is-scheduled-for-when-in-countdown = Codex 可能于 { $when } 重置（还有 { $countdown }）

label-possible-reset-on-when-in-countdown = { $label }：可能于 { $when } 重置（还有 { $countdown }）

new-codex-reset-info = 新的 Codex 重置信息

login-expires-soon = { $v0 } 登录即将到期

it-stops-renewing-on-open-minibar-and-choose-sign-in-again = 将在 { $v0 } 停止续期。打开 Minibar 并选择重新登录。

could-not-clear-usage-data-error = 无法清除用量数据：{ $error }

succeeded-at = { $v0 } 于 { $v1 } 成功

failed-at-error = { $v0 } 于 { $v1 } 失败：{ $error }

key-39df89 = 密钥 { $v0 }

expired = 已到期

jan = 1月

feb = 2月

mar = 3月

apr = 4月

may = 5月

jun = 6月

jul = 7月

aug = 8月

sep = 9月

oct = 10月

nov = 11月

dec = 12月

quota-percent-used = 已用 { $value }%

quota-percent-left = 剩余 { $value }%
quota-all = 全部
quota-word-left = 剩余
quota-word-used = 已用

cloud-amount-used = 已用 { $amount }，共 { $limit }

cloud-amount-left = 剩余 { $amount }，共 { $limit }

range-24h = 24小时

range-7d = 7天

range-30d = 30天

range-90d = 90天

home-usage-title = 用量

# Activity chart grouping
split-type = 类型

split-by-token-type = 按 token 类型拆分柱状图

# OpenRouter key administration
could-not-reach-openrouter = 无法连接到 OpenRouter
openrouter-keys-title = 密钥
openrouter-keys-new = 新建密钥
openrouter-keys-new-title = 新建密钥
openrouter-keys-back = 返回
openrouter-keys-updating = 正在更新…
openrouter-keys-loading = 正在加载密钥…
openrouter-keys-load-failed = 无法加载密钥
openrouter-keys-retry = 重试
openrouter-keys-empty = 此账户还没有密钥。
openrouter-keys-this-app = 本应用
openrouter-keys-no-limit = 无限额
openrouter-keys-of-limit = { $amount } / { $limit }
openrouter-keys-resets-daily = 每日重置
openrouter-keys-resets-weekly = 每周重置
openrouter-keys-resets-monthly = 每月重置
openrouter-keys-expires-on = { $date } 过期
openrouter-keys-expired-on = 已于 { $date } 过期
openrouter-keys-today = 今日 { $amount }
openrouter-keys-usage-breakdown = 今日 { $today } · 本周 { $week } · 本月 { $month } · 总计 { $total }
openrouter-keys-show-all = 显示全部 { $count } 个密钥
openrouter-keys-show-fewer = 收起
openrouter-keys-spending-limit = 支出限额
openrouter-keys-limit-hint = 留空表示不设限额。
openrouter-keys-resets = 重置周期
openrouter-keys-reset-never = 从不
openrouter-keys-reset-daily = 每日
openrouter-keys-reset-weekly = 每周
openrouter-keys-reset-monthly = 每月
openrouter-keys-byok = 将 BYOK 用量计入限额
openrouter-keys-enabled = 已启用
openrouter-keys-delete = 删除
openrouter-keys-delete-tracked = Minibar 也将停止跟踪它。
openrouter-keys-saving = 正在保存…
openrouter-keys-delete-title = 删除“{ $name }”？
openrouter-keys-delete-message = 所有仍在使用此密钥的地方将立即停止工作。此操作无法撤销；停用密钥则可以恢复。
openrouter-keys-keep = 保留密钥
openrouter-keys-delete-confirm = 删除密钥
openrouter-keys-deleting = 正在删除…
openrouter-keys-name = 名称
openrouter-keys-name-placeholder = 例如 laptop-cursor
openrouter-keys-name-required = 请输入密钥名称。
openrouter-keys-invalid-amount = 请输入美元金额，例如 25 或 12.50。
openrouter-keys-expires = 过期时间
openrouter-keys-expires-1-hour = 1 小时
openrouter-keys-expires-1-day = 1 天
openrouter-keys-expires-7-days = 7 天
openrouter-keys-expires-30-days = 30 天
openrouter-keys-expires-90-days = 90 天
openrouter-keys-expires-180-days = 180 天
openrouter-keys-expires-1-year = 1 年
openrouter-keys-expires-never = 永不过期
openrouter-keys-track = 在 Minibar 中跟踪此密钥
openrouter-keys-create = 创建密钥
openrouter-keys-creating = 正在创建…
openrouter-keys-created = 密钥已创建
openrouter-keys-copy = 复制密钥
openrouter-keys-copied = 已复制
openrouter-keys-done = 完成
openrouter-keys-once-title = 此密钥不会再次显示
openrouter-keys-once-message = OpenRouter 只会显示一次新密钥。请立即复制。
openrouter-keys-pinned = 弹出窗口会保持打开，直到你点击“完成”。
openrouter-keys-tracking = 正在将密钥添加到 Minibar…
openrouter-keys-tracked = Minibar 现在正在跟踪此密钥。
openrouter-keys-track-failed = 无法将密钥添加到 Minibar：{ $error }
openrouter-keys-no-management-key = 此账户没有管理密钥。
openrouter-keys-management-key-rejected = OpenRouter 拒绝了管理密钥。请在设置中替换它。
openrouter-keys-not-a-management-key = 此密钥无法管理其他密钥。请使用管理密钥。
openrouter-keys-key-not-found = 此密钥已不存在。
openrouter-keys-untrack = 从应用中移除
openrouter-keys-untracking = 正在移除…
openrouter-keys-untrack-title = 停止跟踪“{ $name }”？
openrouter-keys-untrack-message = Minibar 将忘记此密钥。它在 OpenRouter 上仍可继续使用。
openrouter-keys-tracked-here = Minibar 正在跟踪此密钥。
openrouter-keys-manage-hint = 在设置中添加管理密钥，即可创建、编辑和删除密钥。

# src/ui/settings_window/notifications.rs
notification-sounds = 通知声音

# src/ui/settings_window/notifications.rs
plays-a-short-sound-with-each-notification = 每条通知播放一段简短提示音

use-reset = 使用重置
use-reset-short = 使用
reset-using = 正在应用…
reset-confirm-message = 为此账户使用一次累积重置？这将清除符合条件的速率限制，且无法撤销。
reset-confirm-selected = 使用“{ $name }”？这将清除其涵盖的限制，且无法撤销。
reset-applied = 重置已应用。符合条件的限制已清除。
reset-nothing-to-reset = 目前没有需要重置的限制。
reset-no-credit = 没有可用的重置次数。
reset-already-redeemed = 此重置已使用。
reset-unconfirmed = 无法确认重置。请重试以检查同一请求。
reset-applied-refresh-failed = 重置已应用，但无法加载新限制。请刷新以检查。
reset-in-progress = 此账户已有重置正在进行。
reset-cooldown = 重置处于冷却期。请稍后重试。
reset-rate-limited = 重置请求过多。请稍后重试。
reset-sign-in-again = 请重新登录 Claude 以使用重置。
reset-cli-login-required = 请使用同一账户的 Claude CLI 登录来重置。
reset-invalid-grant = Claude 返回了无效的重置额度。

# src/update.rs
update-downloading = 正在下载更新

# src/update.rs
update-download-progress = { $downloaded } / { $total }

# src/update.rs
update-downloaded = 已下载 { $downloaded }

# src/update.rs
update-installing = 正在安装更新

# src/update.rs
update-unpacking = 正在解压文件…

# src/update.rs
update-restarting = 正在重启 Codex Minibar

# src/update.rs
update-restarting-body = 应用即将重新打开。

# src/ui/settings_window/general.rs
provider-status = 提供商状态

# src/ui/settings_window/general.rs
show-provider-incidents = 显示提供商事件

# src/ui/settings_window/general.rs
show-provider-incidents-description = 每 5 分钟检查 Codex、Claude 和 Cursor 的公开状态页，并在弹出窗口中显示正在进行的事件
show-provider-incidents-grok-build-description = 每 5 分钟检查 Codex、Claude 和 Grok Build 的公开状态页，并在弹出窗口中显示正在进行的事件

# src/ui/settings_window/general.rs
notify-about-new-incidents = 新事件通知

# src/ui/settings_window/general.rs
notify-about-new-incidents-description = 当状态页报告已启用提供商的新事件时显示通知

# src/ui/popup_window/ui/cards.rs
open-status-page = 打开状态页
hide-incident = 隐藏事件
show-incident = 显示事件

# src/surfaces/notifications.rs
provider-incident-title = { $provider }：{ $impact }

# src/ui/popup_window/ui/cards.rs
status-since = 始于 { $time }

# src/providers/status.rs
status-impact-maintenance = 维护

# src/providers/status.rs
status-impact-degraded = 性能下降

# src/providers/status.rs
status-impact-partial-outage = 部分中断

# src/providers/status.rs
status-impact-major-outage = 严重中断

# src/providers/status.rs
status-stage-investigating = 调查中

# src/providers/status.rs
status-stage-identified = 已确定原因

# src/providers/status.rs
status-stage-monitoring = 监控中

# src/providers/status.rs
status-stage-in-progress = 进行中

# src/ui/settings_window/notifications.rs
news-and-status = 动态与状态

# src/update/whats_new.rs
no-summary-for-this-version = 此版本暂无摘要。完整发行说明见 GitHub。

# src/update/whats_new.rs
couldn-t-load-what-s-new = 无法加载新功能。请检查网络连接，或在 GitHub 上查看发行说明。

# src/update/whats_new.rs
full-release-notes = 完整发行说明

# src/ui/settings_window/about.rs
show-what-s-new-after-updating = 更新后显示新功能

# src/ui/settings_window/about.rs
a-short-summary-of-the-release-once-it-s-installed = 安装后显示该版本的简短摘要。

# src/ui/settings_window/about.rs
view = 查看

# src/ui/settings_window/general.rs
popup-shortcut = 弹出窗口快捷键
popup-shortcut-description = 在 Windows 任意位置按下即可显示或隐藏弹出窗口。
shortcut-not-set = 未设置
press-a-shortcut = 请按下快捷键…
popup-shortcut-recording-hint = Esc 取消，Backspace 删除快捷键。
popup-shortcut-needs-modifier = 请包含 Ctrl、Alt 或 Win，或使用 F13–F24。
popup-shortcut-in-use = 此快捷键已被其他应用占用，请选择其他组合。
clear-shortcut = 删除快捷键
taskbar = 任务栏
preview = 预览
taskbar-page-caption = 直接绘制在 Windows 任务栏中、时钟旁边的实时用量组件。它们跟随任务栏主题；单击组件即可打开其提供商的弹出窗口。
taskbar-show-widgets = 在任务栏上显示组件
taskbar-show-widgets-description = 在 Windows 任务栏中绘制下面的组件。
taskbar-position = 位置
taskbar-position-description = 组件在任务栏上的位置。开头最适合居中的任务栏图标。
taskbar-position-tray = 通知区域旁边
taskbar-position-start = 任务栏开头
taskbar-widgets = 组件
taskbar-no-widgets = 暂无组件
taskbar-no-widgets-description = 添加组件以在任务栏上显示额度。
taskbar-show-provider-icon = 显示提供商图标
taskbar-style-glance = 速览
taskbar-style-glance-hint = 提供商图标旁边显示两行文字，就像天气按钮。
taskbar-style-rings-hint = 每个额度一个进度环，旁边显示数值。
taskbar-style-bars-hint = 在提供商图标旁边堆叠细进度条。
taskbar-menu-open = 打开 Codex Minibar
taskbar-menu-settings = 任务栏组件设置
taskbar-menu-hide = 隐藏任务栏组件
taskbar-card-left = 剩余 { $value }
taskbar-card-used = 已用 { $value }
taskbar-card-resets = { $time } 后重置 · { $clock }
taskbar-card-no-data = 正在等待数据
short-5h = 5小时
short-7d = 7天
taskbar-style-nested = 嵌套圆环
taskbar-style-dials = 表盘
taskbar-style-meters = 电量条
taskbar-style-nested-hint = 在一个圆环的空间里放下同心圆环，可在旁边显示数值。
taskbar-style-dials-hint = 每个配额一个小圆环，数字显示在环内。
taskbar-style-meters-hint = 纤细的电量柱，像电池指示器。
taskbar-show-provider-icon-description = 在小组件开头显示提供商标志。
taskbar-show-labels = 显示标签
taskbar-show-labels-description = 在数值旁显示 5小时、7天 等简称。
taskbar-show-values = 显示百分比
taskbar-show-values-description = 小组件上的配额百分比。
taskbar-show-account-count = 显示可用账号数
taskbar-show-account-count-description = 组内仍有剩余额度的账号数量（例如 2/3）。
taskbar-show-pace = 显示进度节奏
taskbar-show-pace-description = 标出按匀速消耗时此刻应达到的用量位置。
taskbar-show-pace-percentage = 显示用量偏差百分比
taskbar-show-pace-percentage-description = 显示实际用量与匀速消耗额度时的预计用量相差多少。
taskbar-color-pace = 用颜色区分用量进度
taskbar-color-pace-description = 红色表示超出进度，绿色表示有余量。
taskbar-pace-sign = 用量偏差的正负号
taskbar-pace-sign-deficit = 超出进度时显示 +
taskbar-pace-sign-reserve = 有余量时显示 +
taskbar-all-accounts = 合并所有账户
taskbar-all-accounts-description = 显示此提供商所有已启用账户的总计：平均剩余量以及仍有配额的账户数。弹出窗口会列出每个账户。
taskbar-all-accounts-title = { $provider } · 所有账户
taskbar-accounts-free = 有配额的账户：{ $free } / { $total }
taskbar-accounts-next = 下一个恢复：{ $time } 后 · { $clock }
taskbar-menu-edit = 编辑此小组件
taskbar-content = 内容
taskbar-content-hint = 小组件在图形旁显示的内容。
taskbar-reset-time = 重置时间
taskbar-reset-time-description = 每个配额何时重置。
taskbar-reset-off = 不显示
taskbar-reset-countdown = 剩余时间
taskbar-reset-clock = 时钟时间
taskbar-cycle = 用鼠标滚轮切换小组件
taskbar-cycle-description = 一次只显示一个小组件；在其上滚动滚轮可切换到下一个。
taskbar-card-tokens = { $count } 个 token
taskbar-click = 单击打开
taskbar-click-description = 单击小组件时打开的弹出窗口页面。
taskbar-click-nearest = 主页；不在主页时打开其标签页
taskbar-click-tab = 提供商标签页
taskbar-click-home = 主页

# src/ui/settings_window/notifications.rs
follow-do-not-disturb = 勿扰模式时暂停

# src/ui/settings_window/notifications.rs
follow-do-not-disturb-description = Windows 勿扰或专注模式开启期间，跳过通知并关闭提示音。你主动发起的操作结果仍会显示。

# src/ui/settings_window/advanced.rs
performance = 性能

# src/ui/settings_window/advanced.rs
game-mode = 游戏模式

# src/ui/settings_window/advanced.rs
game-mode-description = 降低额度和用量的检查频率，以低优先级运行并暂停通知。“自动”会在游戏切到前台时开启，直到游戏关闭。

# src/settings.rs
game-mode-off = 关闭

# src/settings.rs
game-mode-automatic = 自动

# src/settings.rs
game-mode-always = 始终开启

# src/ui/settings_window/notifications.rs
notify-game-mode-changes = 游戏模式切换

# src/ui/settings_window/notifications.rs
notify-game-mode-changes-description = 游戏模式开启或关闭时通知

# src/surfaces/notifications.rs
game-mode-on-title = 游戏模式已开启

# src/surfaces/notifications.rs
game-mode-on-body = 降低额度检查频率并暂停通知

# src/surfaces/notifications.rs
game-mode-on-game-body = { $game } 正在运行。降低额度检查频率并暂停通知

# src/surfaces/notifications.rs
not-a-game = 不是游戏

# src/ui/settings_window/advanced.rs
add-a-game = 添加游戏

# src/ui/settings_window/advanced.rs
add-a-game-description = Windows Game Bar 已识别的游戏以及 Steam、Epic、GOG 和 Xbox 中的游戏会被自动检测。可在此添加其他任何程序。

# src/ui/settings_window/advanced.rs
never-a-game-path = 从不视为游戏 · { $path }

# src/surfaces/notifications.rs
game-mode-off-title = 游戏模式已关闭

# src/surfaces/notifications.rs
game-mode-off-body = 已恢复正常检查和通知

# src/ui/settings_window/command_palette.rs
command-palette = Command Palette

# src/ui/settings_window/command_palette.rs
stream-deck = Stream Deck

# src/ui/settings_window/command_palette.rs
install = 安装

# src/ui/settings_window/command_palette.rs
cmdpal-extension = Command Palette 扩展

# src/ui/settings_window/command_palette.rs
cmdpal-description = 将 Minibar 添加到 PowerToys Command Palette：输入提供商名称即可查看额度，或将条带固定到 Dock。安装需要管理员批准。

# src/ui/settings_window/command_palette.rs
cmdpal-installed-hint = 已安装。在 Command Palette 中输入“minibar”或提供商名称，或通过“编辑 Dock”固定条带。

# src/ui/settings_window/command_palette.rs
cmdpal-downloading = 正在下载扩展…

# src/ui/settings_window/command_palette.rs
cmdpal-installing = 正在等待安装程序。请批准管理员提示以继续。

# src/ui/settings_window/command_palette.rs
cmdpal-installing-short = 正在安装…

# src/ui/settings_window/command_palette.rs
cmdpal-removing = 正在移除扩展…

# src/ui/settings_window/command_palette.rs
cmdpal-failed = 无法安装或移除扩展。

# src/ui/settings_window/command_palette.rs
cmdpal-reinstall = 重新安装

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands = Dock 条带

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands-caption = 每个条带都会出现在 Command Palette 的 Dock 设置中。通过“编辑 Dock”固定它，然后选择位置。

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands = 没有条带

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands-description = 添加条带，将提供商额度固定到 Dock。

# src/ui/settings_window/command_palette.rs
cmdpal-add-band = 添加条带

# src/ui/settings_window/command_palette.rs
cmdpal-band = 条带 { $v0 }

# src/ui/settings_window/command_palette.rs
cmdpal-band-removed = 条带已移除

# src/ui/settings_window/command_palette.rs
cmdpal-remove-band = 移除条带

# src/ui/settings_window/command_palette.rs
cmdpal-content-hint = Dock 将条带显示为标题和下方的副标题。

# src/ui/settings_window/command_palette.rs
cmdpal-indicators-hint = 最多 2 个额度：一个占用标题和副标题，两个各占一行。

# src/ui/popup_window/ui/cards.rs
tibo-banked-reset = Tibo Banked Reset™

# src/ui/popup_window/ui/cards.rs
banked-reset-credit = 已储存的重置

# src/ui/popup_window/ui/cards.rs
before-when = { $when } 之前

# src/ui/popup_window/ui/cards.rs
time-ago = { $time }前

# src/ui/popup_window/ui/cards.rs
new-codex-banked-reset-info = 新的 Codex 储存重置信息

# src/ui/popup_window/ui/cards.rs
a-possible-codex-reset-is-expected-before-when-within-countdown = Codex 可能在 { $when } 之前重置（{ $countdown } 内）

# src/ui/popup_window/ui/cards.rs
label-possible-reset-before-when-within-countdown = { $label }：可能在 { $when } 之前重置（{ $countdown } 内）

# src/ui/popup_window/ui/cards.rs
time-late = 延迟 { $time }

# Floating usage panel
popup-floating = 浮动面板
linux-popup-keep-open = 保持打开
linux-popup-keep-open-description = 切换应用时保持面板打开。在 Wayland 中，右键点击面板标题栏，如果桌面窗口菜单中有“总在最前”，请选择该选项。
linux-popup-unpin = 取消固定面板
popup-floating-description = 保持面板打开，拖动标题栏可移动到其他位置或显示器。
popup-always-on-top = 始终置顶
popup-always-on-top-description = 将面板显示在其他应用上方，切换应用时保持打开。
popup-position = 面板位置
popup-position-description = 下次启动时恢复面板位置。
popup-reset-position = 重置位置
popup-placement = 弹出窗口位置
popup-placement-description = 弹出窗口在屏幕上打开的位置。“自动”会在托盘或任务栏旁打开。
popup-placement-auto = 自动
popup-placement-top-left = 左上
popup-placement-top-center = 顶部居中
popup-placement-top-right = 右上
popup-placement-bottom-left = 左下
popup-placement-bottom-center = 底部居中
popup-placement-bottom-right = 右下
linux-popup-placement-description = 弹出窗口在屏幕上打开的位置。
linux-popup-placement-wayland = 在 Wayland 上，窗口的打开位置由桌面决定，因此此设置仅在 X11 会话中生效。
popup-drag-header = 拖动以移动
popup-close = 关闭面板

show-popup-action-bar = 显示弹出面板操作栏
show-popup-action-bar-description = 在普通弹出面板中显示应用名称和操作按钮。浮动面板始终显示此栏。

# src/ui/settings_window/activation.rs
use-banked-resets-automatically = 自动使用已储备重置

# src/ui/settings_window/activation.rs
spends-a-banked-reset-shortly-before-it-expires = 在已储备重置过期前不久自动应用，避免浪费。当限制没有可清除的用量时跳过。

# src/ui/settings_window/activation.rs
use-before-expiry = 过期前使用

# src/ui/settings_window/activation.rs
how-long-before-a-banked-reset-expires-it-is-applied = 已储备重置在过期前多久应用。

# src/ui/settings_window/providers/page.rs
automatic-resets = 自动重置

# src/app/auto_reset.rs
banked-reset-applied-automatically = 已自动应用已储备重置

# src/providers/instances.rs
this-provider-has-no-banked-resets = 此提供商没有已储备重置。

# src/app/auto_reset.rs
banked-reset-applies-in-minutes = 已储备重置将在 { $minutes } 分钟后应用

# src/ui/settings_window/notifications.rs
before-an-automatic-reset = 自动重置之前

# src/ui/settings_window/notifications.rs
warns-before-a-banked-reset-is-applied-automatically = 在自动应用已储备重置前 10 分钟提醒。

# src/app/auto_reset.rs
apply-reset-now = 立即应用

# src/app/auto_reset.rs
skip-automatic-reset = 取消

# src/app/auto_reset.rs
banked-reset-applied = 已应用已储备重置

# src/ui/settings_window/providers/page.rs
claude-other-account-needs-cli = 额外的 Claude 账户需要 Claude Code CLI。Claude 应用内置的副本只服务于应用自己的账户。
# src/surfaces/tray.rs
linux-no-tray-title = 未找到系统托盘

# src/surfaces/tray.rs
linux-no-tray-body = 启用 AppIndicator 扩展即可在面板中看到 Codex Minibar。再次启动 Codex Minibar 可将其打开。

# src/ui/settings_window/general.rs
start-at-login = 登录时启动

# src/ui/settings_window/general.rs
linux-popup-shortcut-description = 在桌面的键盘设置中添加运行此命令的自定义快捷键，即可显示或隐藏弹出窗口。

# src/ui/settings_window/general.rs
copy-command = 复制命令

# src/ui/settings_window/general.rs
command-copied = 已复制命令

# src/ui/settings_window/about.rs
linux-about-tagline = 免费开源的伴侣应用，在系统托盘中查看 AI 订阅的用量限制、重置和花费。

# src/ui/settings_window/advanced.rs
linux-save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = 将所有设置保存到 .toml 文件。已保存的密钥仍加密保存在这台电脑上。

# src/ui/settings_window/appearance.rs
linux-windows = 系统

# src/ui/settings_window/appearance.rs
linux-windows-follows-your-system-accent = “系统”跟随桌面强调色。

# src/ui/settings_window/appearance.rs
linux-windows-default = 系统默认

# src/ui/settings_window/appearance.rs
linux-popup-theme-description = 仅更改弹出窗口。设置保持自己的外观。

# src/ui/settings_window/appearance.rs
linux-glide-transitions-in-the-popup-and-settings-windows-own-animation = 弹出窗口和设置中的平滑过渡。同时遵循桌面自身的动画设置。

# src/ui/settings_window/providers/dialog.rs
linux-saved-in-windows-user-storage-never-in-the-settings-file = 使用系统密钥环中的密钥加密，绝不写入设置文件。

# src/ui/settings_window/providers/dialog.rs
linux-credential-saved-in-windows-user-storage = 凭据已保存，并使用系统密钥环加密。

# src/ui/settings_window/providers/dialog.rs
linux-api-key-saved-in-windows-user-storage = API 密钥已保存，并使用系统密钥环加密。

# src/ui/settings_window/providers/page.rs
linux-saved-in-windows-user-storage = 已使用系统密钥环加密

# src/ui/settings_window/general.rs
linux-applies-immediately-to-every-app-window-and-notification-auto-fol = 立即应用于所有应用窗口和通知。自动跟随系统语言。

# src/ui/settings_window/providers/dialog.rs
linux-runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = 为 { $name } 运行 Claude Code 自身的登录，将其配置文件夹设为 CLAUDE_CONFIG_DIR。登录信息保留在该文件夹，由 Claude Code 自动续期。

# src/ui/settings_window/advanced.rs
linux-add-a-game-description = 由 Steam 启动的游戏以及 Steam 或 Heroic 库中的游戏会被自动识别。其他程序请在此添加。
linux-popup-shortcut-native-description = 保存在桌面的键盘设置中。更改会立即生效。
linux-popup-shortcut-choose = 设置快捷键
linux-popup-shortcut-dialog-hint = 按下要使用的组合键。它将作为自定义快捷键保存到桌面的键盘设置中。
linux-popup-shortcut-needs-modifier = 请包含 Ctrl、Alt 或 Super，或使用 F13–F24。
linux-popup-shortcut-save-failed = 桌面未接受该快捷键。请重试，或在其键盘设置中添加命令。
# src/ui/settings_window/providers.rs
linux-reads-subscription-quota-from-your-existing-official-agy-windows = 通过现有的官方 agy 登录读取订阅额度。
linux-folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = 包含 agy 可执行文件的文件夹。留空以自动查找。

linux-folder-with-grok-cli = 包含 grok 可执行文件的文件夹。留空以自动查找。
linux-folder-with-command-code-cli = 包含 command-code 或 cmd 的文件夹。留空以自动查找。

usage-currency = 用量货币
usage-currency-description = 所有费用（包括历史用量）均按最新可用汇率显示。
currency-unavailable = 汇率不可用；显示 USD
currency-cached = 已缓存汇率
currency-latest = 最新汇率
currency-usd = 费用货币：USD
currency-daily-cost = 以所选货币显示每日费用
currency-cost-by-model = 按模型统计费用
no-matching-currencies = 没有匹配的货币
currency-symbol = 货币符号
currency-symbol-description = 按输入内容原样显示（包括空格）。留空则使用默认符号。
currency-symbol-position = 符号位置
currency-symbol-before = 金额之前
currency-symbol-after = 金额之后
currency-source = 汇率来源：Exchange Rate API
reads-workbuddy-token-history-from-your-local-workbuddy-transcripts = 从本地 WorkBuddy 会话日志中读取 token 使用历史。

freebuff-daily-hours = 每日小时数
freebuff-wallet = 钱包
freebuff-cli-folder = Freebuff CLI 文件夹
freebuff-cli-folder-description = 包含 Freebuff 启动程序的文件夹。留空可自动查找。
freebuff-sign-in-found = 在此设备上找到了 Freebuff 登录。
freebuff-sign-in-required = 打开 Freebuff 并登录。
freebuff-runtime-description = 从你的 Freebuff 账户读取每日时长和钱包余额。
freebuff-sign-in-rejected = Freebuff 拒绝了你的登录。请在 Freebuff 中重新登录。
freebuff-keychain-unavailable = 无法从系统凭据存储中读取 Freebuff 令牌。
freebuff-quota-unavailable = Freebuff 未返回此账户的配额。

muse-cli-folder = Muse Code CLI 文件夹
muse-cli-folder-description = 包含 muse 启动程序的文件夹。留空即可自动查找。
muse-sign-in-found = 在此设备上找到了 Muse Code 登录。
muse-sign-in-required = 运行 `muse login` 登录 Muse Code。
muse-runtime-description = 从 Muse Code CLI 登录读取你的 Muse Code 套餐、5 小时和每周用量以及令牌历史。
muse-sign-in-rejected = Muse Code 拒绝了你的登录。请重新运行 `muse login`。
muse-device-login-required = Muse Code 需要设备登录。请重新运行 `muse login`。
muse-keychain-unavailable = 无法从系统凭据存储中读取 Muse Code 令牌。
muse-payment-required = Muse Code 需要付款方式。请在 dev.meta.ai 完成账单设置。
muse-no-subscription = 此登录没有有效的 Muse Code 订阅。

add-activation-provider-in-providers-first = 请先在提供商中添加 Codex、Claude 或 Antigravity。
quota-pool = 额度池
both = 两者
provider-pool-label = { $provider } · { $pool }
automatic-activation-pool = 自动激活 · { $pool }

quota-history = 额度历史
quota-history-reset = 检测到重置
quota-history-before = 重置前 { $value }
quota-history-since = 自 { $when } 起未变化
quota-history-gap = 无记录
quota-zoom-in = 放大
quota-zoom-out = 缩小
quota-zoom-help = 滚动滚轮可缩放，拖动可平移，双击可切换缩放。
quota-history-summary = 平均使用 { $average }% · { $total } 个周期中有 { $hits } 个用尽额度
quota-history-summary-left = 平均剩余 { $average }% · { $total } 个周期中有 { $hits } 个用尽额度

taskbar-hover = 小组件
taskbar-hover-description = 选择在主页、提供商标签页以及鼠标悬停在任务栏小组件上时显示的卡片。

account-group = 账号组
group-overview = 概览
account-group-hint = 合并此提供商下所选账号的额度。
create-account-group = 创建组
account-group-required = 请输入组名并选择至少一个可用账号。
account-group-exists = 此提供商已有同名的组。
disband-account-group = 解散组
disband-account-group-confirm = 将移除组“{$name}”。全部 {$count} 个账号仍可单独使用，并保留各自的设置和使用记录。绑定到此组的组件将被停用。
account-group-disbanded = 已解散组“{$name}”
account-group-shared = 共享（默认）
account-group-standalone = 独立
show-group-on-home = 在主页显示组概览
show-group-on-home-hint = 在主页标签中显示此组内所有账号的合并额度。
combine-group-in-usage = 在用量中合并该组
combine-group-in-usage-hint = 在主页用量组件和用量标签页中将该组的账号合并为一条汇总项。
show-account-individually-on-home = 在主页单独显示此账号
show-account-individually-on-home-hint = 在主页中与组概览并列或替代组概览显示此账号的独立卡片。

home-widgets = 主页小组件
home-widgets-hint = 将小组件拖到主页即可添加，拖回此处即可移除。
home-widgets-hint-wayland = 点击小组件即可添加到主页，或点击主页上的 × 移除。
home-widget-added = 已添加
home-widget-remove = 从主页移除
home-widget-drop-to-add = 拖放到此处以添加到主页
home-widget-drop-to-remove = 拖放到此处以从主页移除
home-widget-sample = 示例
home-empty-title = 主页为空
home-empty-hint = 编辑主页以从已启用的提供商添加小组件。

# src/providers/registry.rs (beta providers)
beta = 测试版
beta-provider-tooltip = Minibar 新增的提供商，尚未经过大量账号测试。如有异常，请在 GitHub 上反馈。
premium-requests = 高级请求
chat = 聊天
mcp-tools = MCP
edit-predictions = 编辑预测
github-token = GitHub 令牌
minibar-forgets-the-saved-token-of-name-copilot = Minibar 将删除 { $v0 } 已保存的令牌。若编辑器中已登录 Copilot，仍可继续使用。
minibar-forgets-the-saved-key-of-name = Minibar 将删除 { $v0 } 已保存的密钥。
api-key-from-the-environment = 来自环境变量的 API 密钥
copilot-editor-sign-in = 编辑器中的 Copilot 登录
zed-sign-in = Zed 编辑器登录
copilot-provider-description = 通过编辑器中的 Copilot 登录或 GitHub 令牌读取 Copilot 高级请求和聊天额度。
zai-provider-description = 使用 API 密钥读取 Z.ai GLM Coding Plan 的 5 小时、每周和 MCP 额度。
kimi-provider-description = 使用 Kimi Code API 密钥读取 Kimi Code 的 5 小时、每周和每月额度。
deepseek-provider-description = 使用 API 密钥读取 DeepSeek API 余额。
zed-provider-description = 通过 Zed 编辑器登录读取 Zed 编辑预测和套餐。
needs-a-copilot-sign-in-or-a-github-token = 需要 Copilot 登录或 GitHub 令牌
needs-a-github-token = 需要 GitHub 令牌
sign-in-to-zed-first = 请先登录 Zed
using-the-zed-editor-sign-in = 正在使用 Zed 编辑器登录
using-the-copilot-sign-in-from-your-editor = 正在使用编辑器中的 Copilot 登录
using-an-api-key-from-the-environment = 正在使用环境变量中的 API 密钥
optional-only-needed-without-a-copilot-sign-in-in-your-editor = 可选。仅在编辑器中未登录 Copilot 时需要。
add-the-api-key-of-the-account-to-track-or-set-env = 添加要跟踪账号的 API 密钥，或在启动 Minibar 前设置 { $env }。
found-a-copilot-sign-in-on-this-pc = 在此电脑上找到了 Copilot 登录。
not-found-sign-in-to-copilot-in-your-editor-or-add-a-token-later = 未找到。请在编辑器中登录 Copilot，或稍后添加 GitHub 令牌。
found-an-api-key = 找到了 API 密钥。
add-its-api-key-in-providers-after-setup = 设置完成后，请在“提供商”中添加其 API 密钥。
found-a-zed-sign-in-on-this-pc = 在此电脑上找到了 Zed 登录。
not-found-sign-in-to-zed-before-enabling-it = 未找到。启用前请先登录 Zed。
daily-requests = 每日请求
tokens-per-minute = Token / 分钟
groq-provider-description = 使用 API 密钥从 GroqCloud 读取所选模型的每日请求与每分钟 Token 限额响应头（每次刷新消耗 1 次请求）。
groq-model = 模型
groq-model-description = 查询速率限制响应头的模型。留空则使用 llama-3.1-8b-instant。
github-cli-sign-in = GitHub CLI 登录
using-github-cli-sign-in = 正在使用 GitHub CLI 登录
kimi-code-cli-sign-in = Kimi Code CLI 登录
using-kimi-code-cli-sign-in = 正在使用 Kimi Code CLI 登录
optional-only-needed-without-kimi-cli-or-env = 可选。仅在没有 Kimi Code CLI 登录或 KIMI_CODE_API_KEY 时需要。
