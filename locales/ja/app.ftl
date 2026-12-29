### Codex Minibar application messages.
### Japanese translation; per-message English fallback. Keep $parameters unchanged.

# src/providers/registry.rs
luna-reserve = Luna Reserve

# src/quota/limits.rs
on-pace = 適正ペース

# src/quota/limits.rs
delta-in-deficit = { $delta }% 超過ペース

# src/quota/limits.rs
delta-in-reserve = { $delta }% 余裕あり

# src/surfaces/notifications.rs
msg-5-hour-limit-started = 5時間制限が始まりました

# src/surfaces/notifications.rs
msg-5-hour-limit-reset-and-activated = 5時間制限がリセットされ有効化されました

# src/surfaces/notifications.rs
msg-5-hour-limit-reset = 5時間の利用枠がリセットされました

# src/surfaces/notifications.rs
weekly-limit-reset = 週間の利用枠がリセットされました

# src/surfaces/notifications.rs
name-5-hour = { $name } 5時間

# src/surfaces/notifications.rs
label-limit-is-low = { $label } の利用枠の残量が少なくなっています

# src/ui/popup_window/formatting.rs
expired-at-time = 期限切れ: { $time }

# src/ui/popup_window/formatting.rs
expired-at-time-6c39ff = 期限切れ: { $time } { $v0 }

# src/ui/popup_window/state.rs
never = なし

# src/ui/popup_window/formatting.rs
unlimited = 無制限

# src/ui/popup_window/ui/activity.rs
unavailable = 利用不可

# src/ui/popup_window/formatting.rs
days-d-hours-h = { $days }日 { $hours }時間

# src/ui/popup_window/formatting.rs
days-d = { $days }日

# src/ui/popup_window/formatting.rs
hours-h-minutes-m = { $hours }時間 { $minutes }分

# src/ui/popup_window/formatting.rs
hours-h = { $hours }時間

# src/ui/popup_window/formatting.rs
minutes-m = { $minutes }分

# src/ui/popup_window/formatting.rs
waiting-for-first-update = 最初の更新を待っています

# src/ui/popup_window/formatting.rs
just-now = たった今

# src/ui/popup_window/formatting.rs
seconds-seconds-ago = { $seconds } 秒前

# src/ui/popup_window/formatting.rs
minutes-ago = { $v0 } 分前

# src/ui/popup_window/formatting.rs
updated-elapsed = 最終更新: { $elapsed }

# src/ui/popup_window/state.rs
the-request-timed-out-try-refreshing-again = リクエストがタイムアウトしました。もう一度更新してください。

# src/ui/popup_window/state.rs
the-secure-connection-could-not-be-verified-see-log-for-details = 安全な接続を確認できませんでした。詳細については、「ログ」を参照してください。

# src/ui/popup_window/state.rs
the-provider-closed-the-connection-try-refreshing-again = プロバイダーが接続を閉じました。もう一度更新してください。

# src/ui/popup_window/state.rs
the-provider-s-address-could-not-be-resolved-check-your-connectio = プロバイダーのアドレスを解決できませんでした。接続を確認してください。

# src/ui/popup_window/state.rs
could-not-connect-to-the-provider-check-your-connection-and-try-a = プロバイダーに接続できませんでした。接続を確認して、もう一度試してください。

# src/ui/popup_window/state.rs
the-management-key-was-rejected-update-it-in-settings = 管理キーが拒否されました。設定で更新してください。

# src/ui/popup_window/state.rs
authentication-failed-sign-in-again-or-update-the-provider-key = 認証に失敗しました。再度サインインするか、プロバイダー キーを更新します。

# src/ui/popup_window/state.rs
access-denied-by-the-provider-http-403 = プロバイダーによってアクセスが拒否されました (HTTP 403)。

# src/ui/popup_window/state.rs
too-many-requests-wait-a-few-minutes-before-refreshing-again = リクエストが多すぎます。数分待ってから再度更新してください。

# src/ui/popup_window/state.rs
the-provider-is-temporarily-unavailable-try-again-later = プロバイダーが一時的に利用できなくなりました。後でもう一度試してください。

# src/ui/popup_window/state.rs
the-provider-rejected-the-request-see-log-for-details = プロバイダーがリクエストを拒否しました。詳細については、「ログ」を参照してください。

# src/ui/popup_window/state.rs
the-requested-resource-was-not-found-see-log-for-details = 要求されたリソースが見つかりませんでした。詳細については、「ログ」を参照してください。

# src/ui/popup_window/state.rs
the-provider-returned-an-unexpected-response-try-refreshing-again = プロバイダーから予期しない応答が返されました。もう一度更新してください。

# src/ui/popup_window/state.rs
the-request-failed-see-log-for-details = リクエストは失敗しました。詳細については、「ログ」を参照してください。

# src/ui/popup_window/ui/activity.rs
input = 入力

# src/ui/popup_window/ui/activity.rs
cache = キャッシュ

# src/ui/popup_window/ui/usage.rs
output = 出力

# src/ui/popup_window/ui/activity.rs
input-uncached = 入力 (キャッシュされていない)

# src/ui/popup_window/ui/usage.rs
cached-input = キャッシュされた入力

# src/ui/popup_window/ui/activity.rs
value-partially-priced = { $value }（一部のみ料金算出）

# src/ui/popup_window/ui/activity.rs
could-not-load-model-data-error = モデル データをロードできませんでした: { $error }

# src/ui/popup_window/ui/activity.rs
usage-activity = 利用活動

# src/ui/popup_window/ui/activity.rs
waiting-for-cursor-s-usage-export-refresh-to-retry = Cursor の使用状況のエクスポートを待っています。再試行するには更新してください。
grok-build-waiting-for-export = Grok Build の使用状況のエクスポートを待っています。再試行するには更新してください。

# src/ui/popup_window/ui/activity.rs
model-data-unavailable = モデルデータが利用できません

# src/ui/popup_window/ui/activity.rs
loading-models = モデルをロード中…

# src/ui/popup_window/ui/tooltip.rs
no-model-data = モデルデータがありません

# src/ui/popup_window/ui/activity.rs
no-usage-data = 使用状況データなし

# src/ui/popup_window/ui/activity.rs
no-series-selected = シリーズが選択されていません

# src/ui/popup_window/ui/activity.rs
no-tokens-in-this-period = この期間には { $v0 } トークンはありません

# src/ui/popup_window/ui/activity.rs
loading-model-breakdown = モデル別の内訳を読み込み中

# src/ui/popup_window/ui/activity.rs
group-tokens-or-cost-by-model = モデルごとにトークンまたはコストをグループ化する

# src/ui/popup_window/ui/activity.rs
split-type = 種類

# src/ui/popup_window/ui/activity.rs
split-by-token-type = トークンの種類ごとにバーを分割する

# src/ui/popup_window/ui/usage.rs
model = モデル

# src/ui/popup_window/ui/usage.rs
project = プロジェクト

# src/usage/overview.rs
unknown-project = 不明なプロジェクト
active-threads = 実行中のスレッド
no-active-threads = 実行中のスレッドはありません
checking-threads = 実行中のスレッドを確認中…

# src/ui/popup_window/ui/usage.rs
no-project-usage = この期間のプロジェクトデータはありません

# src/ui/popup_window/ui/usage.rs
tokens = トークン

# src/ui/popup_window/ui/usage.rs
cost = コスト

# src/ui/popup_window/ui/activity.rs
no-cost-data-for-this-period = この期間のコストデータはありません

# src/ui/popup_window/ui/activity.rs
no-token-data-for-this-period = この期間のトークン データはありません

# src/ui/popup_window/ui/activity.rs
daily-cost-in-usd = USD の 1 日あたりの費用

# src/ui/popup_window/ui/activity.rs
daily-token-volume = 毎日のトークン量

# src/ui/popup_window/ui/activity.rs
of-total-models-scroll-for-more = { $total } モデル中 { $v0 }–{ $v1 } · スクロールして続きを表示

# src/ui/popup_window/ui/activity.rs
cost-usd-by-model = モデル別のコスト (USD)

# src/ui/popup_window/ui/activity.rs
tokens-by-model = モデルごとのトークン

# src/settings.rs
today = 今日

# src/ui/popup_window/ui/activity.rs
last-period-days = 過去 { $period } 日間

# src/ui/popup_window/ui/activity.rs
no-data = データなし

# src/ui/popup_window/ui/cards.rs
loading-usage-statistics = 使用状況統計を読み込んでいます…

# src/ui/popup_window/ui/cards.rs
available-balance = 利用可能残高

# src/ui/popup_window/ui/cards.rs
resets-in = リセットまで

# src/ui/popup_window/ui/cards.rs
session-not-started = 未開始

# src/ui/popup_window/ui/cards.rs
expires-in = 有効期限まで

# src/ui/popup_window/ui/cards.rs
usage = 使用量:

# src/ui/settings_window/providers/page.rs
remove-key = キーを削除

# src/ui/popup_window/ui/cards.rs
msg-1-banked-reset = 保存済みリセット 1 回

# src/ui/popup_window/ui/cards.rs
count-banked-resets = { $count } 回のリセット

# src/ui/popup_window/ui/cards.rs
available-to-use = 使用可能

# src/ui/popup_window/ui/cards.rs
no-expiration-date = 有効期限なし

# src/ui/popup_window/ui/cards.rs
banked-reset = 保存済みリセット { $v0 }

# src/ui/popup_window/ui/cards.rs
codex-limits = Codex 制限

# src/ui/popup_window/ui/cards.rs
open-announcement-source = 告知の出典を開く

# src/ui/popup_window/ui/cards.rs
source-not-provided = ソースが提供されていません

# src/ui/popup_window/ui/cards.rs
tibo-reset = Tibo Reset™

# src/ui/settings_window/customize.rs
home = ホーム

# src/ui/popup_window/ui/usage.rs
usage-0bb186 = 使用量

# src/ui/popup_window/ui/footer.rs
settings = 設定

# src/ui/popup_window/ui/footer.rs
install-update = アップデートをインストールする

# src/ui/popup_window/ui/footer.rs
refreshing-limits-and-usage = 利用枠と使用量を更新中…

# src/ui/popup_window/ui/footer.rs
updated = 更新済み{ " " }

# src/ui/popup_window/ui/footer.rs
refresh-last-updated-relative = 更新 · 最終更新: { $relative }
refresh-provider = { $provider } を更新

# src/ui/popup_window/ui/footer.rs
popup-pin = 最前面に固定して開いたままにする
popup-unpin = 固定を解除し、フォーカスを失ったら閉じる

# src/ui/popup_window/ui/home.rs
edit-home = ホームを編集
home-card-layout = レイアウト
home-card-layout-cards = カード
home-card-layout-lines = ライン
home-card-layout-rings = リング
home-card-layout-tiles = タイル
home-card-layout-classic = クラシック
drag-to-reorder = ドラッグして並べ替えます

# src/ui/popup_window/ui/home.rs
drop-here = ここにドロップ

# src/ui/settings_window/general.rs
usage-stats = 使用状況統計

# src/ui/popup_window/ui/usage.rs
loading-usage = 使用量を読み込み中…

# src/ui/settings_window/window.rs
update-failed = アップデートに失敗しました

# src/ui/popup_window/ui/root.rs
something-went-wrong = 何か問題が発生しました

# src/ui/popup_window/ui/root.rs
no-providers-enabled = 有効なプロバイダーがありません

# src/ui/popup_window/ui/root.rs
turn-one-on-in-settings-providers = [設定] > [プロバイダー] で 1 つをオンにします。

# src/ui/popup_window/ui/root.rs
sign-in-again-to-keep-limits-updating = 制限を更新し続けるには、再度サインインしてください。

# src/ui/settings_window/providers/page.rs
sign-in-again = 再度サインイン

# src/ui/popup_window/ui/tooltip.rs
total = 合計

# src/ui/popup_window/ui/usage.rs
enable-a-provider-in-settings-and-include-it-in-usage-stats-to-se = 設定でプロバイダーを有効にし、それを使用状況統計に含めると、ローカルの API の使用状況が表示されます。

# src/ui/popup_window/ui/usage.rs
hourly-cost = 時間当たりのコスト

# src/ui/popup_window/ui/usage.rs
hourly-processed-tokens = 時間ごとに処理されるトークン

# src/ui/popup_window/ui/usage.rs
no-activity-in-this-range = この範囲ではアクティビティはありません

# src/ui/popup_window/ui/usage.rs
day = 日

# src/ui/popup_window/ui/usage.rs
breakdown = 内訳

# src/ui/popup_window/ui/usage.rs
totals = 合計

# src/ui/popup_window/ui/usage.rs
processed-tokens = 処理されたトークン

# src/ui/popup_window/ui/usage.rs
uncached-input = キャッシュされていない入力

# src/ui/popup_window/ui/usage.rs
cache-savings = キャッシュの節約

# src/ui/popup_window/ui/usage.rs
share = 割合

# src/ui/popup_window/ui/usage.rs
hour = 時間

# src/usage/overview.rs
sat = 土

# src/usage/overview.rs
sun = 日

# src/providers/registry.rs
msg-5h-session = 5時間セッション

# src/providers/registry.rs
weekly = 毎週

# src/providers/registry.rs
cursor-models = Cursorモデル

# src/ui/settings_window/tray.rs
other-models = その他のモデル

# src/providers/registry.rs
all-models = 全モデル

# src/ui/settings_window/tray.rs
grok-bot = Grok Bot

# src/providers/registry.rs
monthly = 毎月

# src/providers/registry.rs
spending-limit = 支出制限

# src/providers/registry.rs
gemini = Gemini

# src/providers/registry.rs
claude-gpt = Claude + GPT

# src/providers/registry.rs
gemini-5h = Gemini 5時間

# src/providers/registry.rs
gemini-weekly = Gemini 週間

# src/providers/registry.rs
claude-gpt-5h = Claude + GPT 5時間

# src/providers/registry.rs
claude-gpt-weekly = Claude + GPT 週間

# src/providers/registry.rs
credits = クレジット

# src/providers/registry.rs
monthly-credits = 毎月のクレジット

# src/settings.rs
codex = Codex

# src/settings.rs
claude = Claude

# src/settings.rs
cursor = Cursor

# src/settings.rs
opencode-zen = OpenCode Zen

# src/settings.rs
opencode-go = OpenCode Go

# src/settings.rs
openrouter = OpenRouter

# src/settings.rs
antigravity = Antigravity

# src/settings.rs
grok = Grok

# src/settings.rs
kiro = Kiro

# src/providers/registry.rs
banked-resets = 保存済みリセット

# src/providers/registry.rs
usage-stats-7b9e1a = 使用状況の統計

# src/providers/registry.rs
spending = 支出

# src/settings.rs
separate-tabs = 個別のタブ

# src/settings.rs
grouped-switcher = まとめて表示・切り替え

# src/settings.rs
grouped-all-accounts = グループ化されたすべてのアカウント

# src/settings.rs
openrouter-account = OpenRouterアカウント

# src/settings.rs
yesterday = 昨日

# src/settings.rs
history-retention-must-be-between-1-and-365-days = 履歴の保持期間は 1 ～ 365 日である必要があります

# src/settings.rs
session-low-usage-threshold-must-be-between-1-and-99-percent = セッションの低使用量しきい値は 1 ～ 99 パーセントの範囲にする必要があります

# src/settings.rs
weekly-low-usage-threshold-must-be-between-1-and-99-percent = 毎週の低使用量しきい値は 1 ～ 99 パーセントの範囲にする必要があります

# src/ui/settings_window/about.rs
check-github-for-a-new-version = 新しいバージョンについては GitHub を確認してください

# src/ui/settings_window/about.rs
checking-for-updates = アップデートをチェック中…

# src/ui/settings_window/about.rs
you-re-up-to-date = 最新バージョンです

# src/ui/settings_window/about.rs
update-available = アップデート { $v0 } が利用可能

# src/ui/settings_window/about.rs
installing-update = アップデートをインストール中…

# src/ui/settings_window/about.rs
couldn-t-check-for-updates = アップデートを確認できませんでした

# src/ui/settings_window/about.rs
version = バージョン { $v0 }

# src/ui/settings_window/about.rs
about-tagline = AI サブスクリプションの利用枠、リセット、支出を Windows の通知領域で確認できる無料のオープンソースツール。

# src/ui/settings_window/about.rs
a-new-release-is-ready-to-install = 新しいリリースをインストールする準備ができました。

# src/ui/settings_window/about.rs
what-s-new = 新機能

# src/ui/settings_window/about.rs
update = アップデート

# src/ui/settings_window/about.rs
check-for-updates = 更新を確認

# src/ui/settings_window/about.rs
check-for-updates-on-startup = 起動時にアップデートを確認する

# src/ui/settings_window/about.rs
notify-when-a-new-version-is-found = 新しいバージョンが見つかったら通知する

# src/ui/settings_window/about.rs
github = GitHub

# src/ui/settings_window/about.rs
source-code = ソースコード

# src/ui/settings_window/about.rs
releases = リリース

# src/ui/settings_window/about.rs
see-what-s-new = 新機能を見る

# src/ui/settings_window/about.rs
report-an-issue = 問題を報告

# src/ui/settings_window/about.rs
found-a-bug = バグが見つかりましたか?

# src/ui/settings_window/about.rs
author = 著者

# src/ui/settings_window/onboarding.rs
updates = アップデート

# src/ui/settings_window/about.rs
resources = リソース

# src/usage/overview.rs
mon = 月

# src/usage/overview.rs
tue = 火

# src/usage/overview.rs
wed = 水

# src/usage/overview.rs
thu = 木

# src/usage/overview.rs
fri = 金

# src/ui/settings_window/activation.rs
every-day = 毎日

# src/ui/settings_window/activation.rs
weekdays = 平日

# src/ui/settings_window/activation.rs
weekends = 週末

# src/ui/settings_window/activation.rs
no-days = 日はありません

# src/ui/settings_window/onboarding.rs
start-5-hour-sessions-automatically = 5 時間のセッションを自動的に開始する

# src/ui/settings_window/activation.rs
starts-a-new-session-as-soon-as-a-window-is-available-instead-of = 最初のリクエストを待たず、利用枠が空き次第、新しいセッションを開始します。各アカウントは自身のログイン情報を使用します。

# src/ui/settings_window/activation.rs
add-codex-or-claude-in-providers-first = 先に「プロバイダー」で Codex または Claude を追加してください。

# src/ui/settings_window/activation.rs
off-in-providers = プロバイダーではオフ

# src/ui/settings_window/activation.rs
quiet-periods = 自動開始の休止時間

# src/ui/settings_window/activation.rs
don-t-auto-start-sessions-during-these-times = このような時間帯にはセッションを自動開始しないでください。

# src/ui/settings_window/providers/dialog.rs
add = 追加

# src/ui/settings_window/activation.rs
all-day = 一日中

# src/ui/settings_window/activation.rs
from = から

# src/ui/settings_window/activation.rs
until = まで

# src/ui/settings_window/activation.rs
scheduled-activations = スケジュールされたアクティベーション

# src/ui/settings_window/activation.rs
start-a-5-hour-session-at-a-set-time = 設定した時間に 5 時間のセッションを開始します。

# src/ui/settings_window/activation.rs
time = 時刻

# src/ui/settings_window/activation.rs
turn-on-codex-or-claude-in-providers-first-with-a-config-folder-l = 先に「プロバイダー」で Codex、Claude、または Antigravity をオンにしてください。

# src/ui/settings_window/activation.rs
no-quiet-periods-yet = 休止時間はまだありません。

# src/ui/settings_window/activation.rs
no-scheduled-activations-yet = スケジュールされたアクティベーションはまだありません。

# src/ui/settings_window/activation.rs
unknown-provider = 不明なプロバイダー

# src/ui/settings_window/activation.rs
remove-quiet-period = 休止時間を削除

# src/ui/settings_window/activation.rs
remove-activation = アクティベーションを削除する

# src/ui/settings_window/tray.rs
provider = プロバイダー

# src/ui/settings_window/activation.rs
days = 日数

# src/ui/settings_window/advanced.rs
export-settings = 設定をエクスポート

# src/ui/settings_window/advanced.rs
save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = すべての設定を .toml ファイルに保存します。保存されたキーは Windows ユーザー ストレージに残ります。

# src/ui/settings_window/advanced.rs
export = エクスポート

# src/ui/settings_window/advanced.rs
import-settings = 設定をインポート

# src/ui/settings_window/advanced.rs
replace-the-current-settings-with-a-previously-exported-file = 現在の設定を以前にエクスポートしたファイルに置き換えます。

# src/ui/settings_window/advanced.rs
import = インポート

# src/ui/settings_window/advanced.rs
clear-usage-data = 使用状況データのクリア

# src/ui/settings_window/advanced.rs
delete-the-collected-usage-history-it-is-rebuilt-from-local-provi = 収集した利用履歴を削除します。次回のスキャン時にローカル プロバイダー ログから再構築されます。

# src/ui/settings_window/advanced.rs
clear = 消去

# src/ui/settings_window/advanced.rs
usage-data-clear-failed = 使用量データのクリアに失敗しました

# src/ui/settings_window/advanced.rs
the-background-worker-is-unavailable = バックグラウンド処理が利用できません。

# src/ui/settings_window/advanced.rs
usage-data-cleared = 使用状況データがクリアされました。

# src/ui/settings_window/advanced.rs
reset-all-settings = すべての設定をリセットする

# src/ui/settings_window/advanced.rs
restore-every-default-and-start-the-welcome-flow-again = すべてのデフォルトを復元し、ウェルカム フローを再度開始します。

# src/ui/settings_window/advanced.rs
reset = リセット

# src/ui/settings_window/advanced.rs
backup = バックアップ

# src/ui/settings_window/advanced.rs
data = データ

# src/ui/settings_window/advanced.rs
rendering = 描画

# src/ui/settings_window/advanced.rs
software-rendering = ソフトウェア描画

# src/ui/settings_window/advanced.rs
software-rendering-description = グラフィックス カードではなく CPU でウィンドウを描画します。ゲームが GPU を占有しているときに役立ちますが、アニメーションが滑らかでなくなる場合があります。

# src/ui/settings_window/advanced.rs
settings-exported = 設定がエクスポートされました。

# src/ui/settings_window/advanced.rs
settings-export-failed = 設定のエクスポートに失敗しました

# src/ui/settings_window/advanced.rs
settings-imported = 設定がインポートされました。

# src/ui/settings_window/advanced.rs
settings-import-failed = 設定のインポートに失敗しました

# src/ui/settings_window/advanced.rs
settings-reset-failed = 設定のリセットに失敗しました

# src/ui/settings_window/advanced.rs
reset-all-settings-bbfe66 = すべての設定をリセットしますか?

# src/ui/settings_window/advanced.rs
every-setting-returns-to-its-default-and-the-welcome-flow-opens-a = すべての設定がデフォルトに戻り、ようこそフローが再び開きます。保存されたキーと使用状況データは保持されます。

# src/ui/settings_window/troubleshoot.rs
cancel = キャンセル

# src/ui/settings_window/appearance.rs
windows = Windows

# src/ui/settings_window/appearance.rs
light = ライト

# src/ui/settings_window/appearance.rs
dark = ダーク

# src/ui/settings_window/appearance.rs
color-theme = カラーテーマ

# src/ui/settings_window/appearance.rs
applies-to-settings-the-popup-and-its-tray-menu = 設定、ポップアップ、およびそのトレイ メニューに適用されます。

# src/ui/settings_window/appearance.rs
accent-color = アクセントカラー

# src/ui/settings_window/appearance.rs
windows-follows-your-system-accent = Windows はシステム アクセントに従います。

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/appearance.rs
font = フォント

# src/ui/settings_window/appearance.rs
any-font-installed-on-this-pc = この PC にインストールされているフォント。
no-matching-fonts = 一致するフォントはありません

# src/ui/settings_window/appearance.rs
windows-default = Windowsのデフォルト

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/tray.rs
monochrome = モノクロ

# src/ui/settings_window/appearance.rs
time-format = 時刻形式

# src/ui/settings_window/appearance.rs
msg-12-hour = 12時間

# src/ui/settings_window/appearance.rs
msg-24-hour = 24時間

# src/ui/settings_window/appearance.rs
popup-background = ポップアップの背景
popup-theme = ポップアップテーマ
popup-theme-description = ポップアップのみを変更します。設定では Windows の外観が維持されます。
popup-theme-fluent = Fluent
popup-theme-vercel = Vercel
popup-theme-built-in = 組み込み
popup-theme-vscode = VS Code テーマ
vscode-themes = VS Code テーマ
vscode-themes-description = Visual Studio Code のカラーテーマをポップアップで使用します。Open VSX を閲覧するか、.vsix または .json のテーマファイルをインポートします。
import-theme = テーマのインポート
importing-theme = インポート中…
remove-theme = テーマを削除する
browse-open-vsx = Open VSX を閲覧
browse-open-vsx-description = open-vsx.org レジストリからカラー テーマを検索してインストールします。
search-color-themes = カラーテーマを検索する
open-vsx-search = 検索
open-vsx-browse = 閲覧する
open-vsx-searching = 検索中…
no-themes-found = カラーテーマが見つかりません
open-vsx-load-failed = Open VSX からテーマをロードできませんでした
open-vsx-retry = 再試行
open-vsx-preview-loading = プレビューを読み込み中…
open-vsx-preview-hint = テーマをクリックしてポップアップでプレビューします。インストールするとパック全体が保持されます。テーマのダウンロード ボタンには、そのテーマだけが保持されます。
open-vsx-preview-empty = この拡張機能にはカラーテーマが含まれていません
open-vsx-install = インストール
open-vsx-install-one = このテーマのみをインストールする
open-vsx-installed = インストール済み
open-vsx-installing = インストール中…
theme-installed = テーマがインストールされました
theme-install-failed = テーマをインストールできませんでした
theme-remove-failed = テーマを削除できませんでした

# src/ui/settings_window/appearance.rs
acrylic = Acrylic

# src/ui/settings_window/appearance.rs
mica = Mica

# src/ui/settings_window/appearance.rs
solid = 単色

# src/ui/settings_window/appearance.rs
bottom-bar-size = 下部バーのサイズ

# src/ui/settings_window/appearance.rs
comfortable = ゆったり

# src/ui/settings_window/appearance.rs
compact = コンパクト

# src/ui/settings_window/appearance.rs
popup-corner-radius = ポップアップコーナー半径
popup-borders = 枠線
popup-borders-description = ポップアップのどの部分に枠線を表示するかを選びます
popup-card-borders = カードとコントロール
popup-window-border = ウィンドウの枠線
popup-theme-contrast = コントラスト
popup-theme-contrast-description = VS Code テーマの文字と枠線の強さを調整します
popup-theme-tint = 色合い
popup-theme-tint-description = テーマの背景が Mica または Acrylic のガラスをどれだけ覆うかを調整します

# src/ui/settings_window/appearance.rs
animation-effects = アニメーション効果

# src/ui/settings_window/appearance.rs
glide-transitions-in-the-popup-and-settings-windows-own-animation = ポップアップと設定画面を滑らかに切り替えます。Windows のアニメーション設定にも従います。

# src/ui/settings_window/appearance.rs
popup = ポップアップ

# src/ui/settings_window/appearance.rs
motion = モーション

# src/ui/settings_window/appearance.rs
blue = ブルー

# src/ui/settings_window/appearance.rs
purple = 紫

# src/ui/settings_window/appearance.rs
pink = ピンク

# src/ui/settings_window/appearance.rs
red = 赤

# src/ui/settings_window/appearance.rs
orange = オレンジ

# src/ui/settings_window/appearance.rs
green = 緑

# src/ui/settings_window/appearance.rs
teal = 青緑

# src/ui/settings_window/customize.rs
show-edit-button = 下部バーに編集ボタンを表示
show-edit-button-description = 編集モードではホームにハンドルが表示され、ウィジェットをドラッグして並べ替えられます。ここから開始すれば下部バーをすっきり保てます。
start-editing = 編集を開始

# src/ui/settings_window/customize.rs
use-two-columns = 2 つの列を使用する

# src/ui/settings_window/customize.rs
several-accounts-of-one-provider = 1 つのプロバイダーの複数のアカウント
follow-t3-code-accounts = T3 Code のアカウントを自動で追加
follow-t3-code-accounts-description = T3 Code でサインインした Antigravity アカウントごとに、T3 Code と同じ名前のインスタンスがここに追加されます。

# src/ui/settings_window/customize.rs
separate-tabs-gives-every-instance-its-own-tab-grouped-shows-one = 個別のタブにより、すべてのインスタンスに独自のタブが与えられます。グループ化すると、プロバイダーごとに 1 つのタブが表示され、アカウント スイッチャーまたはすべてのアカウントがスタックされます。

# src/ui/settings_window/customize.rs
use-monochrome-icons = モノクロアイコンを使用する

# src/ui/settings_window/customize.rs
draw-provider-marks-in-the-popup-without-brand-colors = ブランドカラーを使用せずに、ポップアップにプロバイダーマークを描画します。

# src/ui/settings_window/onboarding.rs
show-used-instead-of-remaining = 残量の代わりに使用量を表示

# src/ui/settings_window/customize.rs
show-usage-in-values-when-possible = 可能な場合は使用量を数値で表示

# src/ui/settings_window/customize.rs
adds-exact-used-limit-amounts-next-to-percentages-when-a-provider = プロバイダーが報告するときに、パーセンテージの横に正確な使用量/制限量を追加します。

# src/ui/settings_window/onboarding.rs
show-usage-pace = 使用ペースを表示する

# src/ui/settings_window/onboarding.rs
marks-whether-you-re-burning-quota-faster-or-slower-than-an-even = 均等なペースよりも早くクォータを消費しているか、それとも遅く消費しているかをマークします。

# src/ui/settings_window/onboarding.rs
show-account-name = アカウント名を表示

# src/ui/settings_window/customize.rs
show-on-home-tab = 「ホーム」タブに表示

# src/ui/settings_window/customize.rs
layout = レイアウト

# src/ui/settings_window/customize.rs
donut = ドーナツグラフ

# src/ui/settings_window/customize.rs
cards = カード

# src/ui/settings_window/customize.rs
tabs = タブ
enable-active-threads = 実行中のスレッドを追跡
active-threads-description = ポップアップを開いている間、使用統計に含まれるプロバイダーのアクティビティを表示します。
show-active-threads-tab = 下部のバーに表示
active-threads-tab-description = プロバイダー名の横にあるアクティビティ表示をクリックしても一覧を開けます。
hide-empty-threads-tab = 実行中のスレッドがないときはタブを非表示にする
active-threads-tab-disabled = 先に下部のバーにタブを表示する設定を有効にしてください。
active-threads-disabled = 先にスレッドの追跡を有効にしてください。

# src/ui/settings_window/customize.rs
usage-widget = 使用状況ウィジェット

# src/ui/settings_window/customize.rs
card = カード

# src/ui/settings_window/customize.rs
tab = タブ

# src/ui/settings_window/customize.rs
popup-cards = ポップアップカード

# src/ui/settings_window/customize.rs
choose-which-cards-this-account-shows-on-home-and-on-its-own-tab = このアカウントがホームと独自のタブに表示するカードを選択します。

# src/ui/settings_window/customize.rs
choose-which-cards-this-account-shows-on-its-own-tab-turn-on-show = このアカウントのタブに表示するカードを選択します。ホームのカードを選択するには「ホームで表示」をオンにしてください。

# src/ui/settings_window/general.rs
msg-30-seconds = 30秒

# src/ui/settings_window/general.rs
msg-1-minute = 1分

# src/ui/settings_window/general.rs
msg-2-minutes = 2分

# src/ui/settings_window/general.rs
msg-5-minutes = 5分

# src/ui/settings_window/general.rs
msg-10-minutes = 10分

# src/ui/settings_window/general.rs
msg-15-minutes = 15分

# src/ui/settings_window/general.rs
msg-30-minutes = 30分

# src/ui/settings_window/general.rs
msg-45-minutes = 45分

# src/ui/settings_window/general.rs
msg-60-minutes = 60分

# src/ui/settings_window/onboarding.rs
start-with-windows = Windows と同時に起動

# src/ui/settings_window/general.rs
open-codex-minibar-in-the-tray-when-you-sign-in = サインイン時にトレイで Codex Minibar を開きます。

# src/ui/settings_window/onboarding.rs
refresh-interval = リフレッシュ間隔

# src/ui/settings_window/general.rs
how-often-this-instance-s-quotas-are-read = このインスタンスの利用枠を読み取る間隔です。間隔を長くすると、プロバイダーのリクエスト頻度制限を回避できます。

# src/ui/settings_window/general.rs
enable-usage-stats = 使用状況統計を有効にする

# src/ui/settings_window/general.rs
scan-local-provider-history-for-the-usage-tab-and-cost-totals = 「使用量」タブとコストの合計表示のため、プロバイダーのローカル履歴をスキャンします。

# src/ui/settings_window/general.rs
collection-period = 収集間隔

# src/ui/settings_window/general.rs
how-often-local-provider-history-is-scanned = ローカルプロバイダーの履歴がスキャンされる頻度。

# src/ui/settings_window/general.rs
check-for-confirmed-tibo-resets = 確認された Tibo リセットを確認する

# src/ui/settings_window/general.rs
reads-the-app-s-public-github-feed-and-keeps-the-latest-announcem = アプリのパブリック GitHub フィードを読み取り、最新のお知らせをキャッシュに保持します。

# src/ui/settings_window/general.rs
notify-when-new-reset-info-arrives = 新しいリセット情報が到着したら通知する

# src/ui/settings_window/general.rs
shows-a-notification-when-the-feed-reports-a-possible-reset-never = リセット時ではなく、フィードがリセットの可能性を報告したときに通知を表示します。

# src/ui/settings_window/general.rs
check-every = 確認間隔

# src/ui/settings_window/general.rs
the-feed-is-also-checked-immediately-when-the-app-starts-or-this = フィードは、アプリが起動したとき、またはこのオプションが有効になったときにもすぐにチェックされます。

# src/ui/settings_window/general.rs
msg-1-hour = 1時間

# src/ui/settings_window/general.rs
msg-3-hours = 3時間

# src/ui/settings_window/general.rs
msg-2-hours = 2時間

# src/ui/settings_window/general.rs
msg-5-hours = 5時間

# src/ui/settings_window/general.rs
msg-6-hours = 6時間

# src/ui/settings_window/general.rs
msg-12-hours = 12時間

# src/ui/settings_window/general.rs
msg-24-hours = 24時間

# src/ui/settings_window/general.rs
tibo-resets = Tibo Reset™

# src/ui/settings_window/general.rs
enable-a-provider-in-the-providers-tab-to-include-it-here = [プロバイダー] タブでプロバイダーを有効にして、ここに含めます。

# src/ui/settings_window/general.rs
add-a-management-key = 管理キーを追加する

# src/ui/settings_window/general.rs
usage-statistics-are-off-on-this-provider-s-page = このプロバイダーのページでは使用状況統計がオフになっています

# src/ui/settings_window/general.rs
included-providers = 含まれるプロバイダー

# src/ui/settings_window/general.rs
choose-which-accounts-count-toward-this-machine-s-usage-tab-and-h = このマシンの [使用状況] タブと [ホーム] 合計にどのアカウントをカウントするかを選択します。除外されたアカウントは収集を続け、独自のページに使用状況が表示されます。

# src/ui/settings_window/integrations.rs
download-the-latest-stream-deck-companion-from-github-and-open-it = 最新の Stream Deck コンパニオンを GitHub からダウンロードし、インストーラーを開きます。

# src/ui/settings_window/integrations.rs
downloading-the-latest-stream-deck-companion-from-github = 最新の Stream Deck コンパニオンを GitHub からダウンロードしています...

# src/ui/settings_window/integrations.rs
opening-the-stream-deck-installer = Stream Deck インストーラーを開いています...

# src/ui/settings_window/integrations.rs
the-installer-is-open-finish-the-installation-in-stream-deck = インストーラーが開いています。 Stream Deck へのインストールを完了します。

# src/ui/settings_window/integrations.rs
the-plugin-could-not-be-downloaded-or-opened-try-again = プラグインをダウンロードまたは開くことができませんでした。もう一度やり直してください。

# src/ui/settings_window/integrations.rs
downloading = ダウンロード中...

# src/ui/settings_window/integrations.rs
opening = 開いています…

# src/ui/settings_window/integrations.rs
install-plugin = プラグインのインストール

# src/ui/settings_window/integrations.rs
stream-deck-companion = Stream Deck コンパニオン

# src/ui/settings_window/integrations.rs
check-your-connection-then-try-again = 接続を確認して、もう一度試してください。

# src/ui/settings_window/providers/page.rs
on = オン

# src/ui/settings_window/providers/page.rs
off = オフ

# src/ui/gui/kit.rs
more-options = その他のオプション

# src/ui/gui/kit.rs
custom-color = カスタムカラー

# src/ui/settings_window/troubleshoot.rs
run-troubleshoot-with-ai = AI を使用してトラブルシューティングを実行する

# src/ui/settings_window/log.rs
let-an-installed-ai-cli-read-the-log-and-investigate-a-problem = インストールされた AI CLI にログを読み取らせ、問題を調査させます。

# src/ui/settings_window/log.rs
choose-tool = ツールの選択

# src/ui/settings_window/log.rs
application-log = アプリケーションログ

# src/ui/settings_window/log.rs
log-txt-in-the-app-data-folder = アプリデータフォルダー内のlog.txt。

# src/ui/settings_window/log.rs
open-log-txt = log.txtを開く

# src/ui/settings_window/log.rs
could-not-open-log-txt = log.txtを開けませんでした

# src/ui/settings_window/log.rs
open-logs-folder = ログフォルダーを開く

# src/ui/settings_window/log.rs
could-not-open-logs-folder = ログフォルダーを開けませんでした

# src/ui/settings_window/log.rs
no-log-events-yet = まだログイベントはありません。

# src/ui/settings_window/log.rs
live-tail = リアルタイム表示

# src/ui/settings_window/log.rs
no-supported-ai-tool-found = サポートされている AI ツールが見つかりません

# src/ui/settings_window/log.rs
install-codex-or-claude-code-and-make-it-available-to-minibar = Codex または Claude Code をインストールし、Minibarで使用できるようにします。

# src/ui/settings_window/window.rs
general = 一般

# src/ui/settings_window/window.rs
appearance = 外観

# src/ui/settings_window/window.rs
providers = プロバイダー

# src/ui/settings_window/window.rs
customize = カスタマイズ

# src/ui/settings_window/window.rs
limit-activation = セッションの自動開始

# src/ui/settings_window/window.rs
tray = 通知領域

# src/ui/settings_window/window.rs
notifications = 通知

# src/ui/settings_window/window.rs
advanced = 詳細設定

# src/ui/settings_window/window.rs
log = ログ

# src/ui/settings_window/window.rs
integrations = 統合

# src/ui/settings_window/nav.rs
about-updates = アプリ情報と更新

# src/ui/settings_window/onboarding.rs
successful-activations = アクティベーションの成功

# src/ui/settings_window/onboarding.rs
failed-activations = 失敗したアクティベーション

# src/ui/settings_window/onboarding.rs
when-limits-reset = リミットがリセットされるとき

# src/ui/settings_window/onboarding.rs
when-5-hour-remaining-hits = 5時間枠の残量が { $v0 }% になったとき

# src/ui/settings_window/onboarding.rs
when-weekly-remaining-hits = 週間枠の残量が { $v0 }% になったとき

# src/ui/settings_window/onboarding.rs
low-usage = 利用枠の残量低下

# src/ui/settings_window/notifications.rs
shows-a-notification-once-per-window-when-the-remaining-share-dro = 利用枠の残量がしきい値まで減ると、各利用期間に一度通知します。

# src/ui/settings_window/notifications.rs
threshold = しきい値

# src/ui/settings_window/onboarding.rs
found-in-opencode-auth-or-local-history = OpenCode 認証またはローカル履歴で見つかります。

# src/ui/settings_window/onboarding.rs
not-found-turn-it-on-if-it-s-set-up-elsewhere = 見つかりません。他の場所に設定されている場合はオンにします。

# src/ui/settings_window/onboarding.rs
account-credentials-are-already-set = アカウントの資格情報はすでに設定されています。

# src/ui/settings_window/onboarding.rs
optional-add-accounts-later-in-providers = オプション。後でプロバイダーでアカウントを追加します。

# src/ui/settings_window/onboarding.rs
found-an-official-agy-sign-in-on-this-pc = この PC で公式の agy サインインが見つかりました。

# src/ui/settings_window/onboarding.rs
not-found-sign-in-with-agy-before-enabling-it = 見つかりません。 agy を有効にする前に、agy でサインインしてください。

# src/ui/settings_window/onboarding.rs
found-an-official-grok-cli-sign-in-on-this-pc = この PC で公式 Grok CLI サインインが見つかりました。

# src/ui/settings_window/onboarding.rs
not-found-run-grok-login-before-enabling-it = 見つかりません。有効にする前に grok login を実行してください。

# src/ui/settings_window/onboarding.rs
found-an-official-command-code-cli-sign-in-on-this-pc = この PC で公式 Command Code CLI サインインが見つかりました。

# src/ui/settings_window/onboarding.rs
not-found-run-cmdc-login-before-enabling-it = 見つかりません。有効にする前に cmdc login を実行してください。

# src/ui/settings_window/onboarding.rs
found-kiro-ide-kiro-crew-or-a-signed-in-kiro-cli = Kiro IDE、Kiro Crew、またはサインインした Kiro CLI が見つかりました。

# src/ui/settings_window/onboarding.rs
not-found-install-kiro-ide-or-kiro-crew-or-sign-in-to-kiro-cli = 見つかりません。 Kiro IDE または Kiro Crew をインストールするか、Kiro CLI にサインインします。

# src/ui/settings_window/onboarding.rs
found-on-this-pc = この PC で見つかりました。

# src/ui/settings_window/onboarding.rs
not-found-turn-it-on-if-it-s-installed-somewhere-else = 見つかりません。他の場所にインストールされている場合はオンにします。

# src/ui/settings_window/onboarding.rs
setup-could-not-be-saved = 設定を保存できませんでした

# src/ui/settings_window/onboarding.rs
detected = 検出されました

# src/ui/settings_window/onboarding.rs
starts-a-new-codex-or-claude-session-as-soon-as-a-window-is-avail = 最初のリクエストを待たず、利用枠が空き次第、新しい Codex、Claude、または Antigravity (Gemini) セッションを開始します。

# src/ui/settings_window/onboarding.rs
collect-usage-data = 使用状況データを収集する

# src/ui/settings_window/onboarding.rs
scans-local-provider-history-for-usage-stats = ローカルプロバイダーの履歴をスキャンして使用状況統計を取得します。

# src/ui/settings_window/onboarding.rs
startup = 起動

# src/ui/settings_window/providers/page.rs
features = 機能

# src/ui/settings_window/onboarding.rs
customization = カスタマイズ

# src/ui/settings_window/onboarding.rs
when-a-new-version-is-found = 新しいバージョンが見つかったとき

# src/ui/settings_window/onboarding.rs
activity = アクティビティ

# src/ui/settings_window/onboarding.rs
choose-providers = プロバイダーを選択
choose-a-theme = テーマを選択
theme-step-description = 設定とポップアップの色を選びます。選んだ内容はすぐにポップアップに反映されます。

# src/ui/settings_window/onboarding.rs
we-turned-on-the-providers-found-on-this-pc-you-can-change-this-l = この PC で見つかったプロバイダーをオンにしました。これは後で変更できます。

# src/ui/settings_window/onboarding.rs
general-settings = 一般設定

# src/ui/settings_window/onboarding.rs
you-can-change-these-later-in-settings = これらは後で [設定] で変更できます。

# src/ui/settings_window/onboarding.rs
turn-off-anything-you-don-t-want-to-hear-about-you-can-change-the = 聞きたくないことはすべてオフにしてください。これらは後で [設定] で変更できます。

# src/ui/settings_window/window.rs
back = 戻る

# src/ui/settings_window/onboarding.rs
continue = 続ける

# src/ui/settings_window/tray.rs
done = 完了

# src/ui/settings_window/providers/dialog.rs
details = 詳細

# src/ui/settings_window/providers/dialog.rs
added = 追加されました

# src/ui/settings_window/providers/dialog.rs
reads-the-session-and-weekly-limits-of-a-claude-subscription-with = Claude Code ログインせずに、Claude サブスクリプションのセッションおよび週次制限を読み取ります。

# src/ui/settings_window/providers/dialog.rs
msg-1-open-claude-in-a-separate-browser-profile-or-private-window-sig = 1. 別のブラウザ プロファイルまたはプライベート ウィンドウで Claude を開きます。追跡したいアカウントにサインインし、Claude の設定でその電子メールを確認します。

# src/ui/settings_window/providers/dialog.rs
open-claude-ai = claude.ai を開く

# src/ui/settings_window/providers/dialog.rs
msg-2-in-chrome-or-edge-press-f12-open-application-storage-cookies-an = 2. Chrome または Edge で、F12 キーを押します。 [アプリケーション] > [ストレージ] > [Cookie] を開き、https://claude.ai を選択します。

# src/ui/settings_window/providers/dialog.rs
msg-3-find-sessionkey-copy-its-value-not-its-name-or-the-whole-cookie = 3. sessionKey を探します。名前や Cookie テーブル全体ではなく、その値をコピーして上の欄に貼り付けてください。

# src/ui/settings_window/providers/dialog.rs
how-to-view-cookies-in-chrome = Chrome で Cookie を表示する方法

# src/ui/settings_window/providers/dialog.rs
a-cookie-header-containing-sessionkey-also-works-when-the-session = sessionKey を含む Cookie ヘッダーも機能します。セッションの有効期限が切れたら、ここに新しいセッションを貼り付けます。

# src/ui/settings_window/providers/dialog.rs
use-the-access-token-from-a-claude-code-subscription-login-miniba = Claude Code のサブスクリプションでログインしたアクセス・トークンを使用します。貼り付けたトークンは Minibar で更新できません。可能であれば「ソース: 設定フォルダー」を使用してください。

# src/ui/settings_window/providers/dialog.rs
copy-only-claudeaioauth-accesstoken-starts-with-sk-ant-oat-from-t = そのログインの .credentials.json から claudeAiOauth.accessToken（sk-ant-oat で始まる値）だけを引用符なしでコピーします。claude setup-token は使用しないでください。使用量へのアクセス権がない場合があります。

# src/ui/settings_window/providers/dialog.rs
claude-code-log-in-with-multiple-accounts = Claude Code: 複数のアカウントでログインします

# src/ui/settings_window/providers/dialog.rs
requires-a-claude-subscription-login-with-usage-access-api-keys-a = 使用アクセス権を持つ Claude サブスクリプション ログインが必要です。 API キーと管理者 API キーにはサブスクリプション制限は表示されません。

# src/ui/settings_window/providers/dialog.rs
this-provider = このプロバイダー

# src/ui/settings_window/providers/dialog.rs
track-another-account-or-a-provider-minibar-has-not-shown-yet = 別のアカウントや、Minibar にまだ表示されていないプロバイダーを追加します。

# src/ui/settings_window/providers/dialog.rs
e-g-work = 例: 仕事用

# src/ui/settings_window/providers/page.rs
name = 名前

# src/ui/settings_window/providers/dialog.rs
shown-on-its-tab-home-card-tray-and-notifications = タブ、ホームのカード、通知領域、通知に表示されます。

# src/ui/settings_window/providers/page.rs
badge = バッジ

# src/ui/settings_window/providers/dialog.rs
auto = 自動

# src/ui/settings_window/providers/page.rs
badge-color = バッジの色

# src/ui/settings_window/providers/dialog.rs
up-to-three-letters-empty-uses-the-name-s-initials-badges-show-wh = 最大3文字。空欄の場合は名前の頭文字を使用します。同じプロバイダーで複数のインスタンスが有効な場合にバッジを表示します。

# src/ui/settings_window/window.rs
add-provider = プロバイダーの追加

# src/ui/settings_window/providers/dialog.rs
next = 次へ

# src/ui/settings_window/providers/dialog.rs
minibar-stops-reading-name-and-forgets-its-saved-keys-schedules-t = Minibar は { $name } の読み取りを停止し、保存済みキー、スケジュール、通知領域の表示、ホームの配置を削除します。{ $v0 }

# src/ui/settings_window/providers/dialog.rs
its-config-folder-stays-on-disk = { " " }その設定フォルダーはディスク上に残ります。

# src/ui/settings_window/providers/dialog.rs
delete-name = { $name }を削除しますか？

# src/ui/settings_window/providers/dialog.rs
delete = 削除

# src/ui/settings_window/providers/dialog.rs
finish-signing-in-in-your-browser-cancel-stops-this-login = ブラウザでのサインインを完了します。キャンセルすると、このログインが停止されます。

# src/ui/settings_window/providers/dialog.rs
runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = 構成フォルダーを CLAUDE_CONFIG_DIR として、Claude Code 自身の { $name } ログインを実行します。ログインはそのフォルダーに残り、Claude Code によって最新の状態が保たれます。ネイティブ Windows Claude Code が必要です。

# src/ui/settings_window/providers/dialog.rs
runs-codex-s-own-login-for-name-with-its-config-folder-as-codex-h = CODEX_HOME として設定フォルダーを使用して、{ $name } に対する Codex 自身のログインを実行します。ログインはそのフォルダーに残り、Codex によって最新の状態が保たれます。ネイティブ Codex CLI またはデスクトップ アプリが必要です。

# src/ui/settings_window/providers/dialog.rs
sign-in-to-name = { $name } にサインインする

# src/ui/settings_window/providers/page.rs
sign-in = サインイン

# src/ui/settings_window/providers/dialog.rs
for = { $v0 }用。

# src/ui/settings_window/providers/dialog.rs
browser-session = ブラウザセッション

# src/ui/settings_window/providers/dialog.rs
oauth-token = OAuthトークン

# src/ui/settings_window/providers/dialog.rs
session-key = セッションキー

# src/ui/settings_window/providers/dialog.rs
paste-the-sessionkey-value = sessionKey 値を貼り付けます

# src/ui/settings_window/providers/dialog.rs
oauth-access-token = OAuth アクセストークン

# src/ui/settings_window/providers/dialog.rs
the-saved-credential-is-replaced-only-after-the-new-one-passes-th = 保存された認証情報は、新しい認証情報がチェックに合格した後にのみ置き換えられます。

# src/ui/settings_window/providers/dialog.rs
claude-credential = Claude 資格情報

# src/ui/settings_window/providers/dialog.rs
check-and-save = 確認して保存する

# src/ui/settings_window/providers/dialog.rs
key-name-optional = キー名 (オプション)

# src/ui/settings_window/providers/dialog.rs
e-g-personal = 例: 個人用

# src/ui/settings_window/providers/dialog.rs
leave-blank-to-use-the-name-from-openrouter = OpenRouter の名前を使用するには、空白のままにします。

# src/ui/settings_window/providers/dialog.rs
minibar-checks-the-key-with-openrouter-before-saving-it = Minibar は保存前に OpenRouter でキーを確認します。

# src/ui/settings_window/providers/dialog.rs
replace-api-key = APIキーを置き換えます

# src/ui/settings_window/providers/page.rs
add-api-key = APIキーを追加

# src/ui/settings_window/providers/page.rs
management-key = 管理キー

# src/ui/settings_window/providers/dialog.rs
create-one-under-settings-management-keys-on-openrouter-ai = openrouter.ai の [設定] → [管理キー] で作成します。

# src/ui/settings_window/providers/dialog.rs
replace-management-key = 管理キーを交換する

# src/ui/settings_window/providers/page.rs
add-management-key = 管理キーの追加

# src/ui/settings_window/providers/dialog.rs
key-name = キー名

# src/ui/settings_window/providers/page.rs
rename-key = キーの名前を変更する

# src/ui/settings_window/providers/dialog.rs
save = 保存

# src/ui/settings_window/providers/dialog.rs
this-key = このキー

# src/ui/settings_window/providers/dialog.rs
minibar-stops-tracking-hint-the-key-keeps-working-on-openrouter = Minibarは { $hint } の追跡を停止します。キーは OpenRouter で動作し続けます。

# src/ui/settings_window/providers/dialog.rs
remove-api-key = API キーを削除しますか?

# src/ui/settings_window/tray.rs
remove = 削除する

# src/ui/settings_window/providers/dialog.rs
minibar-stops-showing-credit-balance-and-usage-history-for-the-ke = Minibarに { $v0 } のクレジット残高と使用履歴が表示されなくなります。キーは OpenRouter で動作し続けます。

# src/ui/settings_window/providers/dialog.rs
remove-management-key = 管理キーを削除しますか?

# src/ui/settings_window/providers/dialog.rs
saved-in-windows-user-storage-never-in-the-settings-file = Windows ユーザー ストレージに保存され、設定ファイルには保存されません。

# src/ui/settings_window/providers/dialog.rs
save-key = キーを保存

# src/ui/settings_window/providers/dialog.rs
minibar-forgets-the-saved-key-of-it-keeps-working-with-opencode = Minibarは { $v0 } の保存されたキーを忘れます。 OpenCode で動作し続けます。

# src/ui/settings_window/providers/dialog.rs
signing-in = サインイン中…

# src/ui/settings_window/providers/page.rs
checking = 確認中…

# src/ui/settings_window/providers/dialog.rs
choose-a-provider = プロバイダーを選択します。

# src/ui/settings_window/providers/dialog.rs
reason-it-is-already-in-the-list = { $reason }。すでにリストに入っています。

# src/ui/settings_window/providers/dialog.rs
added-name = { $name }を追加しました。

# src/ui/settings_window/providers/dialog.rs
could-not-add-the-provider-error = プロバイダーを追加できませんでした: { $error }

# src/ui/settings_window/providers.rs
this-provider-no-longer-exists = このプロバイダーはもう存在しません。

# src/ui/settings_window/providers/dialog.rs
could-not-delete-the-provider-error = プロバイダーを削除できませんでした: { $error }

# src/ui/settings_window/providers/dialog.rs
paste-a-credential-first = 最初に認証情報を貼り付けます。

# src/ui/settings_window/providers/dialog.rs
credential-saved-in-windows-user-storage = 認証情報は Windows ユーザー ストレージに保存されます。

# src/ui/settings_window/providers/dialog.rs
paste-a-key-first = 最初にキーを貼り付けます。

# src/ui/settings_window/providers/dialog.rs
this-account-no-longer-exists = このアカウントはもう存在しません。

# src/ui/settings_window/providers/dialog.rs
api-key-saved-in-windows-user-storage = API キーは Windows ユーザー ストレージに保存されます。

# src/ui/settings_window/providers/dialog.rs
management-key-replaced = 管理キーを交換しました。

# src/ui/settings_window/providers/dialog.rs
management-key-added = 管理キーが追加されました。

# src/ui/settings_window/providers/dialog.rs
could-not-rename-the-key-error = キーの名前を変更できませんでした: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-renamed = API キーの名前が変更されました。

# src/ui/settings_window/providers/dialog.rs
could-not-remove-the-key-error = キーを削除できませんでした: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-removed = API キーが削除されました。

# src/ui/settings_window/providers/dialog.rs
management-key-removed = 管理キーが削除されました。

# src/ui/settings_window/providers/dialog.rs
could-not-save-the-key-error = キーを保存できませんでした: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-saved = API キーが保存されました。

# src/ui/settings_window/providers/dialog.rs
switch-source-to-config-folder-to-sign-in = サインインするには「ソース」を「設定フォルダー」に切り替えてください。

# src/ui/settings_window/providers/dialog.rs
this-provider-has-no-config-folder = このプロバイダーには構成フォルダーがありません。

# src/ui/settings_window/providers/dialog.rs
another-instance-already-reads-this-config-folder-choose-a-differ = 別のインスタンスがすでにこの構成フォルダーを読み取っています。最初に別のフォルダーを選択してください。

# src/ui/settings_window/providers/dialog.rs
this-provider-has-no-sign-in = このプロバイダーにはサインインがありません。

# src/ui/settings_window/providers/dialog.rs
signed-in-its-cli-keeps-the-login-fresh-in-its-config-folder = { $v0 } がサインインしました。CLI は、config フォルダー内でログインを最新の状態に保ちます。

# src/ui/settings_window/providers/page.rs
no-keys-yet = まだ鍵がありません

# src/ui/settings_window/providers/page.rs
management-key-5c8cf2 = { " " }· 管理キー

# src/ui/settings_window/providers/page.rs
using-a-saved-credential = 保存された認証情報の使用

# src/ui/settings_window/providers/page.rs
paste-a-credential-under-account = 「アカウント」の下に資格情報を貼り付けます

# src/ui/settings_window/providers/page.rs
needs-an-api-key-or-opencode-sign-in = API キーまたは OpenCode サインインが必要です

# src/ui/settings_window/providers/page.rs
needs-an-api-key = API キーが必要です

# src/ui/settings_window/providers/page.rs
not-found-set-its-folder-under-runtime = 見つかりませんでした。そのフォルダーを「ランタイム」の下に設定します。

# src/ui/settings_window/providers/page.rs
using-a-saved-api-key = 保存した API キーの使用

# src/ui/settings_window/providers/page.rs
using-opencode-sign-in-or-local-history = OpenCode サインインまたはローカル履歴の使用

# src/ui/settings_window/providers/page.rs
reading-cli = { $cli }を読む

# src/ui/settings_window/providers/page.rs
reading-crew = { $crew }を読む

# src/ui/settings_window/providers/page.rs
reading-app = { $app }を読む

# src/ui/settings_window/providers/page.rs
checking-kiro-ide-kiro-crew-and-cli = Kiro IDE、Kiro Crew、および CLI をチェックしています…

# src/ui/settings_window/providers/page.rs
checking-installed-app-and-cli = インストールされているアプリと CLI を確認しています…

# src/ui/settings_window/providers/page.rs
checking-cli = CLIをチェック中…

# src/ui/settings_window/providers/page.rs
checking-installed-app = インストールされているアプリを確認しています…

# src/ui/settings_window/providers/page.rs
no-providers-yet-add-one-to-start-reading-limits = プロバイダーがまだありません。追加すると利用枠の読み取りを開始します。

# src/ui/settings_window/providers/page.rs
is-off-so-it-doesn-t-appear-in-the-minibar-or-tray-turn-it-on-to = { $v0 } は無効のため、Minibar や通知領域に表示されません。有効にすると使用量の読み取りを開始します。

# src/ui/settings_window/providers/page.rs
replace-chatgpt-logo-with-codex = ChatGPT ロゴを Codex に置き換えます
use-cursor-name = Grok Build の代わりに Cursor と表示
show-fable-inside-the-weekly-bar = 週間バーの中に Fable を表示
draws-the-fable-only-limit-as-a-colored-segment-of-the-weekly-bar = Fable 専用の制限を、別のカードではなく週間バーの色付きセグメントとして表示します。

# src/ui/settings_window/providers/page.rs
limits-only = 利用枠のみ

# src/ui/settings_window/providers/page.rs
delete-provider = プロバイダーの削除

# src/ui/settings_window/providers/page.rs
display-name = 表示名

# src/ui/settings_window/providers/page.rs
shown-on-popup-tabs-home-cards-the-tray-and-notifications = ポップアップのタブ、ホームのカード、通知領域、通知に表示されます。

# src/ui/settings_window/providers/page.rs
up-to-three-letters-leave-empty-to-use-the-name-s-initials-shown = 文字は3文字まで。名前のイニシャルを使用する場合は、空白のままにします。プロバイダーが複数のインスタンスを有効にしている場合に表示されます。

# src/ui/settings_window/providers/page.rs
auto-uses-a-neutral-plate-that-follows-the-theme = オートではテーマに沿ったニュートラルプレートを採用。

# src/ui/settings_window/providers/page.rs
show-on-home = ホームで表示

# src/ui/settings_window/providers/page.rs
its-provider-tab-stays-available-when-hidden-from-home = そのプロバイダー タブは、ホームから非表示になっている場合でも利用可能なままです。

# src/ui/settings_window/providers/page.rs
credential = 認証情報

# src/ui/settings_window/providers/page.rs
signed-in-as-identity = { $identity } としてサインインしています

# src/ui/settings_window/providers/page.rs
saved-in-windows-user-storage = Windows ユーザーストレージに保存

# src/ui/settings_window/providers/page.rs
paste-a-sessionkey-or-an-oauth-access-token = sessionKey または OAuth アクセス トークンを貼り付けます。

# src/ui/settings_window/providers/page.rs
reads-limits-only-minibar-cannot-refresh-a-pasted-credential = 利用枠のみを読み取ります。貼り付けた認証情報は Minibar で更新できません。

# src/ui/settings_window/providers/page.rs
replace-credential = 資格情報を置き換える

# src/ui/settings_window/providers/page.rs
add-credential = 認証情報の追加

# src/ui/settings_window/providers/page.rs
signed-in-account = サインインしたアカウント

# src/ui/settings_window/providers/page.rs
not-signed-in-yet-or-no-limits-read-so-far = 未サインイン、または利用枠がまだ読み取られていません。

# src/ui/settings_window/providers/page.rs
account = アカウント

# src/ui/settings_window/providers/page.rs
runtime = 実行環境

# src/ui/settings_window/providers/page.rs
minibar-finds-these-automatically = { $v0 } Minibarはこれらを自動的に見つけます。

# src/ui/settings_window/providers/page.rs
in-use = 使用中

# src/ui/settings_window/providers/page.rs
found = 見つかりました

# src/ui/settings_window/providers/page.rs
copy-path = パスをコピーする

# src/ui/settings_window/providers/page.rs
open-folder = フォルダーを開く

# src/ui/settings_window/providers/page.rs
path-copied = パスがコピーされました。

# src/ui/settings_window/providers/page.rs
not-installed-or-installed-somewhere-minibar-doesn-t-look = 未インストール、または Minibar の検索対象外の場所にインストールされています。

# src/ui/settings_window/providers/page.rs
not-found = 見つかりません

# src/ui/settings_window/providers/page.rs
choose-folder = フォルダを選択してください…

# src/ui/settings_window/providers/page.rs
select-folder = フォルダを選択

# src/ui/settings_window/providers/page.rs
choose-folder-1838a4 = フォルダーを選択してください

# src/ui/settings_window/providers/page.rs
only-needed-if-automatic-detection-misses-your-install = 自動検出でインストールが失敗する場合にのみ必要です。

# src/ui/settings_window/providers/page.rs
source = ソース

# src/ui/settings_window/providers/page.rs
config-folder-reads-the-claude-code-login-in-claude-config-dir-ma = Config フォルダーは、CLAUDE_CONFIG_DIR の Claude Code ログインを読み取ります。手動認証情報は、貼り付けられた認証情報からのみ制限を読み取ります。

# src/ui/settings_window/providers/page.rs
config-folder = 設定フォルダー

# src/ui/settings_window/providers/page.rs
manual = マニュアル

# src/ui/settings_window/providers/page.rs
passed-to-the-cli-as-env-leave-empty-to-use = CLI に { $env } として渡されます。 { $v0 } を使用するには、空のままにしておきます。

# src/ui/settings_window/providers/page.rs
the-standard-folder = 標準フォルダー

# src/ui/settings_window/providers/page.rs
a-folder-minibar-creates-for-this-instance = Minibarがこのインスタンス用に作成するフォルダー

# src/ui/settings_window/providers/page.rs
other-already-reads-this-folder-two-instances-must-not-share-a-lo = { $other } がすでにこのフォルダーを読み取っています。同じログイン情報を2つのインスタンスで共有すると使用量が二重に集計されるため、共有しないでください。

# src/ui/settings_window/providers/page.rs
automatic-activation = 自動アクティベーション

# src/ui/settings_window/providers/page.rs
starts-this-account-s-5-hour-window-when-it-resets-using-its-own = このアカウントの利用枠がリセットされたら、自身のログイン情報で5時間セッションを開始します。スケジュールと休止時間は「セッションの自動開始」で設定します。

# src/ui/settings_window/providers/page.rs
usage-statistics = 使用状況の統計

# src/ui/settings_window/providers/page.rs
scans-this-instance-s-local-history-for-its-usage-card-turn-off-t = 使用量カードの表示のため、このインスタンスのローカル履歴をスキャンします。収集を完全に停止するにはオフにしてください。

# src/ui/settings_window/providers/page.rs
opencode-sign-in-or-local-history = OpenCode サインインまたはローカル履歴

# src/ui/settings_window/providers/page.rs
found-in-opencode-auth-environment-a-saved-key-or-local-history = OpenCode 認証、環境、保存されたキー、またはローカル履歴で見つかります。

# src/ui/settings_window/providers/page.rs
nothing-found-in-opencode-auth-environment-or-local-history = OpenCode 認証、環境、またはローカル履歴に何も見つかりませんでした。

# src/ui/settings_window/providers/page.rs
replace-key = キーを交換する

# src/ui/settings_window/providers/page.rs
optional-only-needed-without-opencode-sign-in-on-this-pc = オプション。この PC で OpenCode サインインを行わない場合にのみ必要です。

# src/ui/settings_window/providers/page.rs
add-the-key-of-the-account-this-instance-tracks = このインスタンスが追跡するアカウントのキーを追加します。

# src/ui/settings_window/providers/page.rs
keys = キー

# src/ui/settings_window/providers/page.rs
a-management-key-shows-credit-balance-and-usage-history-api-keys = 管理キーにはクレジット残高や利用履歴が表示されます。 API キーには、キーごとの費用が表示されます。

# src/ui/settings_window/providers/page.rs
could-not-read-the-saved-key-reopen-this-page-to-retry = 保存されたキーを読み取れませんでした。このページをもう一度開いて再試行してください。

# src/ui/settings_window/providers/page.rs
credit-balance-and-account-wide-usage-history = クレジット残高とアカウント全体の使用履歴

# src/ui/settings_window/providers/page.rs
not-added-add-one-to-see-credit-balance-and-usage-history = 追加されていません。クレジット残高と使用履歴を確認するには、1 つ追加します。

# src/ui/settings_window/providers/page.rs
last-updated = 最終更新日 { $v0 }、{ $v1 }

# src/ui/settings_window/providers/page.rs
no-api-keys-yet-add-one-to-track-spend-per-key = API キーはまだありません。キーごとの支出を追跡するには 1 つ追加します。

# src/ui/settings_window/providers/page.rs
key = キー

# src/ui/settings_window/providers/page.rs
spend = 支出

# src/ui/settings_window/providers/page.rs
limit = 利用上限

# src/ui/settings_window/providers/page.rs
error-reopen-this-page-to-retry = { $error }。このページをもう一度開いて再試行してください。

# src/ui/settings_window/providers/page.rs
could-not-read-key = キーを読み取れませんでした

# src/ui/settings_window/providers/page.rs
not-saved = 保存されていません

# src/ui/settings_window/providers/page.rs
unnamed = 無名

# src/ui/settings_window/providers/page.rs
of-the-limit = { $v1 } 制限の { $v0 }

# src/ui/settings_window/providers/page.rs
no-spend-limit-key-spend-account-credits-purchased = 支出上限なし。キーの支出: { $v0 }。アカウントで購入したクレジット: { $v1 }。

# src/ui/settings_window/providers/page.rs
none = なし

# src/ui/settings_window/providers/page.rs
add-key = キーを追加

# src/ui/settings_window/providers.rs
openrouter-account-credentials-are-configured = OpenRouter アカウントの資格情報が構成されています

# src/ui/settings_window/providers.rs
saved-api-key = 保存された API キー

# src/ui/settings_window/providers.rs
saved-credential = 保存された認証情報

# src/ui/settings_window/providers.rs
opencode-auth-json-or-local-database = OpenCode auth.json またはローカル データベース

# src/ui/settings_window/providers.rs
that-doesn-t-look-like-an-openrouter-key-keys-start-with-sk-or = OpenRouter キーとは思えません。キーは sk-or- で始まります。

# src/ui/settings_window/providers.rs
codex-cli-folder = Codex CLI フォルダー

# src/ui/settings_window/providers.rs
claude-code-cli-folder = Claude Code CLI フォルダー

# src/ui/settings_window/providers.rs
cursor-app-folder = Cursorアプリフォルダー
grok-build-app-folder = Grok Buildアプリフォルダー

# src/ui/settings_window/providers.rs
grok-cli-folder = Grok CLI フォルダー

# src/ui/settings_window/providers.rs
command-code-cli-folder = Command Code CLI フォルダー

# src/ui/settings_window/providers.rs
kiro-ide-folder = Kiro IDE フォルダー

# src/ui/settings_window/providers.rs
kiro-crew-app-path = Kiro Crew アプリのパス

# src/ui/settings_window/providers.rs
kiro-cli-folder = Kiro CLI フォルダー

# src/ui/settings_window/providers.rs
reads-the-signed-in-codex-cli-or-desktop-app = サインインした Codex CLI またはデスクトップ アプリを読み取ります。

# src/ui/settings_window/providers.rs
reads-your-existing-claude-code-login = 既存の Claude Code ログインを読み取ります。

# src/ui/settings_window/providers.rs
reads-the-signed-in-cursor-app-for-this-billing-cycle = この請求サイクルのサインイン済み Cursor アプリを読み取ります。
grok-build-billing-description = この請求サイクルのサインイン済み Grok Build アプリを読み取ります。

# src/ui/settings_window/providers.rs
reads-zen-auth-and-local-opencode-history = Zen 認証とローカルの OpenCode 履歴を読み取ります。

# src/ui/settings_window/providers.rs
reads-go-quota-windows-and-local-opencode-history = Go クォータ ウィンドウとローカル OpenCode 履歴を読み取ります。

# src/ui/settings_window/providers.rs
reads-api-key-usage-and-spend-limits-a-management-key-also-enable = API キーの使用量と使用制限を読み取ります。管理キーを使用すると、使用履歴やクレジット残高も確認できます。

# src/ui/settings_window/providers.rs
reads-subscription-quota-from-your-existing-official-agy-windows = 既存の公式 agy Windows サインインからサブスクリプション クォータを読み取ります。

# src/ui/settings_window/providers.rs
reads-supergrok-subscription-credits-from-your-existing-official = 既存の公式 Grok CLI サインインから SuperGrok サブスクリプション クレジットを読み取ります。

# src/ui/settings_window/providers.rs
reads-command-code-5h-weekly-and-monthly-credits-from-your-existin = 既存の公式 CLI サインインから Command Code の 5 時間、週次、月次クレジットを読み取ります。

# src/ui/settings_window/providers.rs
fetches-kiro-s-live-monthly-credits-with-its-shared-sign-in-recog = 共有サインインを使用して、Kiro のライブ月間クレジットを取得します。 IDE、Crew、および CLI インストールを認識します。

# src/ui/settings_window/providers.rs
codex-desktop-app = Codex デスクトップ アプリ

# src/ui/settings_window/providers.rs
codex-cli = Codex CLI

# src/ui/settings_window/providers.rs
claude-desktop-app = Claude デスクトップ アプリ

# src/ui/settings_window/providers.rs
claude-code-cli = Claude Code CLI

# src/ui/settings_window/providers.rs
cursor-app = Cursorアプリ
grok-build-app = Grok Buildアプリ

# src/ui/settings_window/providers.rs
antigravity-app = Antigravityアプリ
antigravity-profile-folder = Antigravity プロファイルフォルダー
antigravity-default-profile = 空欄にすると agy の既定のサインインを使います。サインイン済みプロファイルの GEMINI_HOME を選ぶこともできます。
antigravity-isolated-profile = サインイン済みの T3 Code プロファイルを選ぶか、GEMINI_HOME をこのフォルダーに設定して SSH モードで agy acp --login を実行してください。
antigravity-renewal-failed = Antigravity プロファイルのセッションが期限切れで、agy は更新できませんでした。T3 Code でこのアカウントを開くか、このプロファイルで agy acp を実行してください

# src/ui/settings_window/providers.rs
grok-cli = Grok CLI

# src/ui/settings_window/providers.rs
command-code-cli = Command Code CLI

# src/ui/settings_window/providers.rs
kiro-ide = Kiro IDE

# src/ui/settings_window/providers.rs
kiro-crew = Kiro Crew

# src/ui/settings_window/providers.rs
kiro-cli = Kiro CLI

# src/ui/settings_window/providers.rs
supports-one-instance = { $v0 } は 1 つのインスタンスをサポートします

# src/ui/settings_window/tray.rs
numbers = 数字

# src/ui/settings_window/tray.rs
progress-bars = プログレスバー

# src/ui/settings_window/tray.rs
rings = リング

# src/ui/settings_window/tray.rs
reset-time = リセット時刻

# src/ui/settings_window/tray.rs
countdown = カウントダウン

# src/ui/settings_window/tray.rs
status = ステータス

# src/ui/settings_window/tray.rs
fixed = 固定

# src/ui/settings_window/tray.rs
app-accent = アプリのアクセント

# src/ui/settings_window/tray.rs
percentages-as-digits = パーセンテージを数字で表示

# src/ui/settings_window/tray.rs
one-bar-per-indicator = インジケーターごとに 1 つのバー

# src/ui/settings_window/tray.rs
nested-rings-one-per-indicator = ネストされたリング、インジケーターごとに 1 つ

# src/ui/settings_window/tray.rs
when-the-limit-resets = リミットがリセットされるとき

# src/ui/settings_window/tray.rs
time-left-until-the-reset = リセットまでの残り時間

# src/ui/settings_window/tray.rs
used = 使用済み

# src/ui/settings_window/tray.rs
remaining = 残り

# src/ui/settings_window/tray.rs
app-icon = アプリアイコン

# src/ui/settings_window/tray.rs
widget = ウィジェット { $v0 }

# src/ui/settings_window/tray.rs
the-codex-minibar-icon = Codex Minibar アイコン

# src/ui/settings_window/tray.rs
style-no-indicators = { $style } · インジケーターなし

# src/ui/settings_window/tray.rs
widget-removed = ウィジェットが削除されました

# src/ui/settings_window/tray.rs
undo = 元に戻す

# src/ui/settings_window/tray.rs
tray-icon = トレイアイコン

# src/ui/settings_window/tray.rs
shows-the-app-icon = アプリのアイコンを表示します。

# src/ui/settings_window/tray.rs
add-widget = ウィジェットを追加する

# src/ui/settings_window/tray.rs
add-app-icon = アプリアイコンを追加

# src/ui/settings_window/tray.rs
move-up = 上へ移動

# src/ui/settings_window/tray.rs
move-down = 下へ移動

# src/ui/settings_window/tray.rs
edit = 編集

# src/ui/settings_window/tray.rs
duplicate = 複製

# src/ui/settings_window/tray.rs
shows-the-codex-minibar-icon-in-the-notification-area-it-has-no-i = 通知領域に Codex Minibar アイコンを表示します。設定するインジケーターはありません。

# src/ui/settings_window/tray.rs
style = スタイル

# src/ui/settings_window/tray.rs
up-to-max-indicators-quotas-drawn-in-this-order-expand-one-to-cha = 最大 { $max_indicators } 個の利用枠をこの順序で表示します。項目を展開すると変更できます。

# src/ui/settings_window/tray.rs
indicators = 指標

# src/ui/settings_window/tray.rs
remove-widget = ウィジェットを削除する

# src/ui/settings_window/tray.rs
add-indicator = インジケーターを追加

# src/ui/settings_window/tray.rs
unsupported = サポートされていない{ $v0 }

# src/ui/settings_window/tray.rs
remove-indicator = インジケーターを削除

# src/ui/settings_window/tray.rs
unsupported-bba2a8 = サポートされていません ({ $v0 })

# src/ui/settings_window/tray.rs
unavailable-0c5d75 = 利用不可 ({ $v0 })

# src/ui/settings_window/tray.rs
metric = 指標

# src/ui/settings_window/tray.rs
show = 表示する

# src/ui/settings_window/tray.rs
color = 色

# src/ui/settings_window/tray.rs
fixed-color = 固定色

# src/ui/settings_window/troubleshoot.rs
troubleshooting-could-not-start = トラブルシューティングを開始できませんでした

# src/ui/settings_window/troubleshoot.rs
choose-which-installed-ai-tool-should-investigate-the-problem = インストールされているどの AI ツールが問題を調査するかを選択します。

# src/ui/settings_window/troubleshoot.rs
open-terminal = ターミナルを開く

# src/ui/settings_window/window.rs
version-is-available = { $version }は利用可能です

# src/ui/settings_window/window.rs
update-now = 今すぐアップデートしてください

# src/ui/settings_window/window.rs
missing-a-provider = プロバイダーが見つかりませんか?

# src/ui/settings_window/window.rs
ask-for-it-or-build-it-yourself = 依頼するか、自分で構築してください。

# src/ui/settings_window/window.rs
request-a-provider = プロバイダーの追加を要望

# src/ui/settings_window/window.rs
contribute-one = プロバイダーを実装

# src/surfaces/tray.rs
disabled = 無効

# src/update.rs
update-complete = アップデート完了

# src/update.rs
now-running-version = 現在{ $version }を実行しています。

# src/usage/overview.rs
past-24h = 過去24時間

# application
language = 言語

# application
applies-immediately-to-every-app-window-and-notification-auto-fol = すべての画面と通知に即座に適用されます。「自動」は Windows の表示言語に従います。

# application
auto-windows = 自動 (Windows)

# application
english = 英語

# application
msg-russian = Русский

# application
codex-minibar-settings = Codex Minibar の設定

# application
welcome-to-codex-minibar = Codex Minibar へようこそ

# application
exit = 終了

# application
update-available-67fd3a = 利用可能なアップデート

# application
name-weekly = 毎週 { $name }

# application
tokens-94e0b9 = { $v0 }: { $v1 } トークン

# application
requests-priced = { $v0 } 件のリクエスト · { $v1 } 件の料金算出済み

# application
requests = { $v0 } 件のリクエスト

# application
credits-338f52 = クレジット

# application
cloud-session-credits = クラウドセッションクレジット

# application
name-login-expires-in-days-left = { $name } のログインは { $days_left } 日後に期限切れになります

# application
name-error = { $name }エラー

# application
sessions = { $v0 } セッション

# application
api-estimate = API 料金の推定

# application
start-to-end = { $start } ～ { $end }

# application
to = { $v0 } ～ { $v1 }

# application
share-1-of-other = { $v0 } の { $share }% · { $other }

# application
excluded-other = 除外 · { $other }

# application
exclude-from-usage-stats = クリックして使用状況統計から除外します

# application
include-in-usage-stats = クリックして使用状況統計に含めます

# application
cost-885dc4 = コスト

# application
tokens-339143 = トークン

# application
sessions-0e5e29 = · { $v0 } セッション

# application
api-key = APIキー

# application
api-keys = API キー

# application
name-deleted = { $name } を削除しました。

# application
openrouter-api-key-no-longer-exists = OpenRouter API キーは存在しません

# application
openrouter-account-no-longer-exists = OpenRouter アカウントはもう存在しません

# application
credit = { $v0 } クレジット

# application
agy-cli-folder = agy CLI フォルダー

# application
folder-with-codex-exe-codex-cmd-or-codex-ps1-leave-empty-to-find = codex.exe、codex.cmd、または codex.ps1 のフォルダー。自動的に検索されるようにするには、空のままにします。

# application
folder-with-claude-exe-claude-cmd-or-claude-ps1-leave-empty-to-fi = claude.exe、claude.cmd、または claude.ps1 のフォルダー。自動的に検索されるようにするには、空のままにします。

# application
folder-with-cursor-exe-leave-empty-to-find-it-automatically-usage = Cursor.exeのあるフォルダー。自動的に検索されるようにするには、空のままにします。使用量は引き続きサインインしたプロファイルから取得されます。

# application
folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = agy.exe、agy.cmd、または agy.ps1 のフォルダー。自動的に検索されるようにするには、空のままにします。

# application
folder-with-grok-exe-grok-cmd-or-grok-ps1-leave-empty-to-find-it = grok.exe、grok.cmd、または grok.ps1 のフォルダー。自動的に検索されるようにするには、空のままにします。

# src/ui/settings_window/providers.rs
folder-with-cmdc-cmd-or-cmdc-ps1-leave-empty-to-find-it-automati = cmdc.cmd または cmdc.ps1 のフォルダー。自動的に検索されるようにするには、空のままにします。

# application
folder-containing-kiro-exe-or-the-executable-itself-leave-empty-t = Kiro.exe を含むフォルダー、または実行可能ファイル自体。自動的に検索されるようにするには、空のままにします。

# application
folder-containing-kirocrew-exe-or-the-executable-itself-leave-emp = KiroCrew.exe を含むフォルダー、または実行可能ファイル自体。ユーザーごとおよびすべてのユーザーのインストールを自動的に検出するには、空のままにします。

# application
folder-containing-kiro-cli-exe-or-the-executable-itself-leave-emp = kiro-cli.exe を含むフォルダー、または実行可能ファイル自体。自動的に検索されるようにするには、空のままにします。

# application
off-45080e = { $v0 } (オフ)

# application
each-widget-is-one-icon-in-the-notification-area-indicators-show = 各ウィジェットは通知領域の1つのアイコンです。インジケーターはプロバイダーの利用枠を数字、バー、リング、リセット時刻で表示します。

# application
a-reset-clock-follows-one-quota = リセット時計は1つの利用枠を表示します。

# application
ai-tool = AIツール

# application
msg-7-days = 7日間

# application
msg-30-days = 30日

# application
msg-90-days = 90日

# application
yellow = 黄色

# application
custom = カスタム

# application
not-available-for-manual-credentials-switch-source-to-config-fold = 手動で入力した認証情報では利用できません。「ソース」を「設定フォルダー」に切り替えてください。

# application
opencode-s-local-history-is-tracked-by-the-first-opencode-instanc = OpenCode のローカル履歴は、最初の OpenCode インスタンスによって追跡されます。

# application
this-provider-has-no-local-usage-history = このプロバイダーにはローカルでの使用履歴がありません。

# application
this-provider-has-no-session-window-to-start = このプロバイダーには、開始するセッション ウィンドウがありません。

# application
this-provider-does-not-use-a-config-folder = このプロバイダーは構成フォルダーを使用しません。

# application
could-not-save-provider-settings-error-restoring-its-previous-cre = プロバイダー設定を保存できませんでした ({ $error })。以前の資格情報の復元も失敗しました ({ $rollback_error })。

# API key count in the provider header.
api-key-count = { $v0 } 個の API キー

# Application copy
widen-home-and-usage-drag-home-blocks-between-columns-provider-ta = ホームと使用量の表示を広げます。ホームのブロックを列の間でドラッグできます。プロバイダーのタブはコンパクトなままです。

# Application copy
a-possible-codex-reset-is-scheduled-for-when-in-countdown = Codex のリセットが { $when } に予定されている可能性があります（あと { $countdown }）

# Application copy
label-possible-reset-on-when-in-countdown = { $label }: { $when } にリセットの可能性（あと { $countdown }）

# Application copy
new-codex-reset-info = 新しいCodexリセット情報

# Application copy
login-expires-soon = { $v0 } ログインの有効期限がまもなく切れます

# Application copy
it-stops-renewing-on-open-minibar-and-choose-sign-in-again = { $v0 } に自動更新が停止します。Minibar を開き、「再度サインイン」を選択してください。

# Application copy
could-not-clear-usage-data-error = 使用状況データをクリアできませんでした: { $error }

# Application copy
succeeded-at = { $v0 } は { $v1 } で成功しました

# Application copy
failed-at-error = { $v0 } が { $v1 } で失敗しました: { $error }

# Application copy
key-39df89 = キー { $v0 }

# Application copy
expired = 期限切れ

# Application copy
jan = 1月

# Application copy
feb = 2月

# Application copy
mar = 3月

# Application copy
apr = 4月

# Application copy
may = 5月

# Application copy
jun = 6月

# Application copy
jul = 7月

# Application copy
aug = 8月

# Application copy
sep = 9月

# Application copy
oct = 10月

# Application copy
nov = 11月

# Application copy
dec = 12月

# { $value }% used
quota-percent-used = { $value }% 使用済み

# { $value }% left
quota-percent-left = 残り { $value }%
quota-all = 全体
quota-word-left = 残り
quota-word-used = 使用済み

# { $amount } of { $limit } used
cloud-amount-used = { $limit } 中 { $amount } 使用済み

# { $amount } of { $limit } left
cloud-amount-left = { $limit } 中、残り { $amount }

# Short usage range
range-24h = 24時間

# Short usage range
range-7d = 7日

# Short usage range
range-30d = 30日

# Short usage range
range-90d = 90日

# Home usage card title
home-usage-title = 使用量

# OpenRouter key administration

could-not-reach-openrouter = OpenRouter に到達できませんでした


openrouter-keys-title = キー


openrouter-keys-new = 新しいキー


openrouter-keys-new-title = 新しいキー


openrouter-keys-back = 戻る


openrouter-keys-updating = 更新中…


openrouter-keys-loading = キーをロード中…


openrouter-keys-load-failed = キーをロードできませんでした


openrouter-keys-retry = 再試行


openrouter-keys-empty = このアカウントにはまだ鍵がありません。


openrouter-keys-this-app = このアプリ


openrouter-keys-no-limit = 制限なし


openrouter-keys-of-limit = { $amount } / { $limit }


openrouter-keys-resets-daily = 毎日リセットされる


openrouter-keys-resets-weekly = 毎週リセット


openrouter-keys-resets-monthly = 毎月リセット


openrouter-keys-expires-on = 有効期限は{ $date }です


openrouter-keys-expired-on = 期限切れ { $date }


openrouter-keys-today = 今日 { $amount }


openrouter-keys-usage-breakdown = 今日 { $today } · 週 { $week } · 月 { $month } · 合計 { $total }


openrouter-keys-show-all = すべての { $count } 個のキーを表示


openrouter-keys-show-fewer = 表示数を減らす


openrouter-keys-spending-limit = 支出制限


openrouter-keys-limit-hint = 制限を設けない場合は空のままにします。


openrouter-keys-resets = リセット


openrouter-keys-reset-never = なし


openrouter-keys-reset-daily = 毎日


openrouter-keys-reset-weekly = 毎週


openrouter-keys-reset-monthly = 毎月


openrouter-keys-byok = 制限に向けて BYOK の使用量をカウントします


openrouter-keys-enabled = 有効


openrouter-keys-delete = 削除


openrouter-keys-delete-tracked = Minibar での追跡も停止します。


openrouter-keys-saving = 保存中…


openrouter-keys-delete-title = 「{ $name }」を削除しますか?


openrouter-keys-delete-message = このキーを使用中のアプリやサービスは直ちに動作しなくなります。削除は元に戻せません。無効化なら後から元に戻せます。


openrouter-keys-keep = キーを保持


openrouter-keys-delete-confirm = キーを削除


openrouter-keys-deleting = 削除中…


openrouter-keys-name = 名前


openrouter-keys-name-placeholder = 例: laptop-cursor


openrouter-keys-name-required = キーの名前を入力します。


openrouter-keys-invalid-amount = 25 または 12.50 などのドル金額を入力します。


openrouter-keys-expires = 有効期限


openrouter-keys-expires-1-hour = 1時間


openrouter-keys-expires-1-day = 1日


openrouter-keys-expires-7-days = 7日間


openrouter-keys-expires-30-days = 30日


openrouter-keys-expires-90-days = 90日


openrouter-keys-expires-180-days = 180日


openrouter-keys-expires-1-year = 1年


openrouter-keys-expires-never = 有効期限なし


openrouter-keys-track = Minibarでこのキーを追跡する


openrouter-keys-create = キーの作成


openrouter-keys-creating = 作成中…


openrouter-keys-created = キーが作成されました


openrouter-keys-copy = キーをコピーする


openrouter-keys-copied = コピーされました


openrouter-keys-done = 完了


openrouter-keys-once-title = このキーは二度と表示されません


openrouter-keys-once-message = OpenRouter では新しいキーは一度しか表示されません。今すぐコピーしてください。


openrouter-keys-pinned = 「完了」を押すまで、ポップアップは開いたままになります。


openrouter-keys-tracking = Minibar にキーを追加中…


openrouter-keys-tracked = Minibarはこのキーを追跡するようになりました。


openrouter-keys-track-failed = Minibar にキーを追加できませんでした: { $error }


openrouter-keys-no-management-key = このアカウントには管理キーがありません。


openrouter-keys-management-key-rejected = OpenRouter が管理キーを拒否しました。設定で置き換えてください。


openrouter-keys-not-a-management-key = このキーは他のキーを管理できません。管理キーを使用します。


openrouter-keys-key-not-found = このキーはもう存在しません。


openrouter-keys-untrack = アプリから削除


openrouter-keys-untracking = 削除中…


openrouter-keys-untrack-title = 「{ $name }」の追跡を停止しますか？


openrouter-keys-untrack-message = Minibar はこのキーを忘れます。OpenRouter ではそのまま使えます。


openrouter-keys-tracked-here = Minibar がこのキーを追跡しています。


openrouter-keys-manage-hint = キーを作成・編集・削除するには、設定で管理キーを追加してください。

# src/ui/settings_window/notifications.rs
notification-sounds = 通知音

# src/ui/settings_window/notifications.rs
plays-a-short-sound-with-each-notification = 通知ごとに短い音を再生します

use-reset = リセットを使用
use-reset-short = 使用
reset-using = 適用中…
reset-confirm-message = このアカウントの蓄積されたリセットを1回使用しますか？対象の利用制限が解除されます。この操作は取り消せません。
reset-confirm-selected = 「{ $name }」を使用しますか？対象の利用制限が解除されます。この操作は取り消せません。
reset-applied = リセットを適用しました。対象の利用制限が解除されました。
reset-nothing-to-reset = 現在リセットする制限はありません。
reset-no-credit = 使用できるリセットは残っていません。
reset-already-redeemed = このリセットは使用済みです。
reset-unconfirmed = リセットを確認できませんでした。再試行して同じリクエストを確認してください。
reset-applied-refresh-failed = リセットを適用しましたが、新しい制限を読み込めませんでした。更新して確認してください。
reset-in-progress = このアカウントではリセットが進行中です。
reset-cooldown = リセットは待機期間中です。後でもう一度お試しください。
reset-rate-limited = リセットのリクエストが多すぎます。後でもう一度お試しください。
reset-sign-in-again = リセットを使用するには Claude に再度ログインしてください。
reset-cli-login-required = 同じアカウントの Claude CLI ログインを使用してリセットしてください。
reset-invalid-grant = Claude が無効なリセット権を返しました。

# src/update.rs
update-downloading = アップデートをダウンロード中

# src/update.rs
update-download-progress = { $downloaded } / { $total }

# src/update.rs
update-downloaded = { $downloaded } ダウンロード済み

# src/update.rs
update-installing = アップデートをインストール中

# src/update.rs
update-unpacking = ファイルを展開しています…

# src/update.rs
update-restarting = Codex Minibar を再起動しています

# src/update.rs
update-restarting-body = まもなくアプリが再び開きます。

# src/ui/settings_window/general.rs
provider-status = プロバイダーのステータス

# src/ui/settings_window/general.rs
show-provider-incidents = プロバイダーのインシデントを表示

# src/ui/settings_window/general.rs
show-provider-incidents-description = Codex、Claude、Cursor の公開ステータスページを 5 分ごとに確認し、進行中のインシデントをポップアップに表示します
show-provider-incidents-grok-build-description = Codex、Claude、Grok Build の公開ステータスページを 5 分ごとに確認し、進行中のインシデントをポップアップに表示します

# src/ui/settings_window/general.rs
notify-about-new-incidents = 新しいインシデントを通知

# src/ui/settings_window/general.rs
notify-about-new-incidents-description = 有効なプロバイダーの新しいインシデントがステータスページで報告されると通知します

# src/ui/popup_window/ui/cards.rs
open-status-page = ステータスページを開く
hide-incident = 障害を非表示
show-incident = 障害を表示

# src/surfaces/notifications.rs
provider-incident-title = { $provider }: { $impact }

# src/ui/popup_window/ui/cards.rs
status-since = { $time } から

# src/providers/status.rs
status-impact-maintenance = メンテナンス

# src/providers/status.rs
status-impact-degraded = パフォーマンス低下

# src/providers/status.rs
status-impact-partial-outage = 部分的な障害

# src/providers/status.rs
status-impact-major-outage = 大規模な障害

# src/providers/status.rs
status-stage-investigating = 調査中

# src/providers/status.rs
status-stage-identified = 原因特定

# src/providers/status.rs
status-stage-monitoring = 監視中

# src/providers/status.rs
status-stage-in-progress = 実施中

# src/ui/settings_window/notifications.rs
news-and-status = お知らせとステータス

# src/update/whats_new.rs
no-summary-for-this-version = このバージョンの概要はまだありません。詳しいリリースノートは GitHub にあります。

# src/update/whats_new.rs
couldn-t-load-what-s-new = 新機能を読み込めませんでした。接続を確認するか、GitHub のリリースノートをご覧ください。

# src/update/whats_new.rs
full-release-notes = 詳しいリリースノート

# src/ui/settings_window/about.rs
show-what-s-new-after-updating = アップデート後に新機能を表示

# src/ui/settings_window/about.rs
a-short-summary-of-the-release-once-it-s-installed = インストール後にリリースの概要を表示します。

# src/ui/settings_window/about.rs
view = 表示

# src/ui/settings_window/general.rs
popup-shortcut = ポップアップのショートカット
popup-shortcut-description = Windows のどこからでも押すと、ポップアップを表示または非表示にします。
shortcut-not-set = 未設定
press-a-shortcut = ショートカットを押してください…
popup-shortcut-recording-hint = Esc でキャンセル、Backspace でショートカットを削除します。
popup-shortcut-needs-modifier = Ctrl、Alt、Win のいずれかを含めるか、F13〜F24 を使ってください。
popup-shortcut-in-use = このショートカットは別のアプリで使用されています。別の組み合わせを選んでください。
clear-shortcut = ショートカットを削除
taskbar = タスク バー
preview = プレビュー
taskbar-page-caption = Windows のタスク バー内、時計の横に描画されるライブ使用状況ウィジェットです。タスク バーのテーマに従い、クリックするとそのプロバイダーのポップアップが開きます。
taskbar-show-widgets = タスク バーにウィジェットを表示
taskbar-show-widgets-description = 以下のウィジェットを Windows のタスク バー内に描画します。
taskbar-position = 位置
taskbar-position-description = タスク バー上のウィジェットの位置です。先頭はアイコンを中央揃えにしている場合に最適です。
taskbar-position-tray = 通知領域の横
taskbar-position-start = タスク バーの先頭
taskbar-widgets = ウィジェット
taskbar-no-widgets = ウィジェットはまだありません
taskbar-no-widgets-description = ウィジェットを追加すると、タスク バーに利用枠を表示できます。
taskbar-show-provider-icon = プロバイダーのアイコンを表示
taskbar-style-glance = ひと目
taskbar-style-glance-hint = 天気ボタンのように、プロバイダーのアイコンと 2 行のテキストを表示します。
taskbar-style-rings-hint = 利用枠ごとのプログレス リングと、その横の値を表示します。
taskbar-style-bars-hint = プロバイダーのアイコンの横に細いプログレス バーを重ねて表示します。
taskbar-menu-open = Codex Minibar を開く
taskbar-menu-settings = タスク バー ウィジェットの設定
taskbar-menu-hide = タスク バー ウィジェットを非表示
taskbar-card-left = 残り { $value }
taskbar-card-used = { $value } 使用済み
taskbar-card-resets = { $time } 後にリセット · { $clock }
taskbar-card-no-data = データを待機中
short-5h = 5時間
short-7d = 7日
taskbar-style-nested = 入れ子のリング
taskbar-style-dials = ダイヤル
taskbar-style-meters = メーター
taskbar-style-nested-hint = 1 つ分のスペースに同心円のリング。必要なら横に値を表示します。
taskbar-style-dials-hint = クォータごとの小さなリングで、中に数値を表示します。
taskbar-style-meters-hint = バッテリー表示のような細いレベルの柱。
taskbar-show-provider-icon-description = ウィジェットの先頭にプロバイダーのマークを表示します。
taskbar-show-labels = ラベルを表示
taskbar-show-labels-description = 値の横に 5時間、7日 などの短い名前を表示します。
taskbar-show-values = パーセントを表示
taskbar-show-values-description = ウィジェット上のクォータのパーセント。
taskbar-show-account-count = 利用可能なアカウント数を表示
taskbar-show-account-count-description = グループ内でまだクォータが残っているアカウント数（例：2/3）。
taskbar-show-pace = ペースを表示
taskbar-show-pace-description = 均等に消費した場合の現在の使用量の位置に印を付けます。
taskbar-show-pace-percentage = ペースをパーセントで表示
taskbar-show-pace-percentage-description = クォータを均等に使った場合の想定使用量と、実際の使用量との差を表示します。
taskbar-color-pace = ペース表示を色分け
taskbar-color-pace-description = 赤は超過ペース、緑は余裕があることを示します。
taskbar-pace-sign = ペースの符号
taskbar-pace-sign-deficit = 超過ペースなら +
taskbar-pace-sign-reserve = 余裕があれば +
taskbar-all-accounts = すべてのアカウントをまとめる
taskbar-all-accounts-description = このプロバイダーの有効なすべてのアカウントの合計を表示します。平均残量と、まだクォータが残っているアカウント数です。ポップアップには各アカウントが表示されます。
taskbar-all-accounts-title = { $provider } · すべてのアカウント
taskbar-accounts-free = クォータのあるアカウント: { $total } 件中 { $free } 件
taskbar-accounts-next = 次の復帰まで { $time } · { $clock }
taskbar-menu-edit = このウィジェットを編集
taskbar-content = 内容
taskbar-content-hint = ウィジェットがグラフィックの横に表示する内容。
taskbar-reset-time = リセット時刻
taskbar-reset-time-description = 各クォータがリセットされるタイミング。
taskbar-reset-off = 表示しない
taskbar-reset-countdown = 残り時間
taskbar-reset-clock = 時刻
taskbar-cycle = マウスホイールでウィジェットを切り替え
taskbar-cycle-description = ウィジェットを 1 つずつ表示し、その上でホイールを回すと次に切り替わります。
taskbar-card-tokens = { $count } トークン
taskbar-click = クリックで開く
taskbar-click-description = ウィジェットをクリックしたときに開くポップアップのページ。
taskbar-click-nearest = ホーム（なければプロバイダーのタブ）
taskbar-click-tab = プロバイダーのタブ
taskbar-click-home = ホーム

# src/ui/settings_window/notifications.rs
follow-do-not-disturb = 応答不可モード中は一時停止

# src/ui/settings_window/notifications.rs
follow-do-not-disturb-description = Windows の応答不可モードまたは集中モードがオンの間、通知を表示せず音も鳴らしません。自分で開始した操作の結果は表示されます。

# src/ui/settings_window/advanced.rs
performance = パフォーマンス

# src/ui/settings_window/advanced.rs
game-mode = ゲームモード

# src/ui/settings_window/advanced.rs
game-mode-description = 制限と使用状況の確認頻度を下げ、低い優先度で動作し、通知を一時停止します。「自動」ではゲームが前面に来たときにオンになり、ゲームを終了するまで続きます。

# src/settings.rs
game-mode-off = オフ

# src/settings.rs
game-mode-automatic = 自動

# src/settings.rs
game-mode-always = 常にオン

# src/ui/settings_window/notifications.rs
notify-game-mode-changes = ゲームモードの切り替え

# src/ui/settings_window/notifications.rs
notify-game-mode-changes-description = ゲームモードのオン・オフを通知します

# src/surfaces/notifications.rs
game-mode-on-title = ゲームモード オン

# src/surfaces/notifications.rs
game-mode-on-body = 制限の確認頻度を下げ、通知を一時停止しています

# src/surfaces/notifications.rs
game-mode-on-game-body = { $game } を実行中です。制限の確認頻度を下げ、通知を一時停止しています

# src/surfaces/notifications.rs
not-a-game = ゲームではない

# src/ui/settings_window/advanced.rs
add-a-game = ゲームを追加

# src/ui/settings_window/advanced.rs
add-a-game-description = Windows Game Bar が認識しているゲームと、Steam、Epic、GOG、Xbox のゲームは自動で検出されます。その他のプログラムはここで追加できます。

# src/ui/settings_window/advanced.rs
never-a-game-path = ゲームとして扱わない · { $path }

# src/surfaces/notifications.rs
game-mode-off-title = ゲームモード オフ

# src/surfaces/notifications.rs
game-mode-off-body = 通常の確認と通知に戻りました

# src/ui/settings_window/command_palette.rs
command-palette = Command Palette

# src/ui/settings_window/command_palette.rs
stream-deck = Stream Deck

# src/ui/settings_window/command_palette.rs
install = インストール

# src/ui/settings_window/command_palette.rs
cmdpal-extension = Command Palette 拡張機能

# src/ui/settings_window/command_palette.rs
cmdpal-description = PowerToys Command Palette に Minibar を追加します。プロバイダー名を入力すると上限を確認でき、バンドを Dock にピン留めできます。インストールには管理者の承認が必要です。

# src/ui/settings_window/command_palette.rs
cmdpal-installed-hint = インストール済み。Command Palette で「minibar」またはプロバイダー名を入力するか、「Dock を編集」からバンドをピン留めしてください。

# src/ui/settings_window/command_palette.rs
cmdpal-downloading = 拡張機能をダウンロードしています…

# src/ui/settings_window/command_palette.rs
cmdpal-installing = インストーラーを待っています。続行するには管理者の確認を承認してください。

# src/ui/settings_window/command_palette.rs
cmdpal-installing-short = インストール中…

# src/ui/settings_window/command_palette.rs
cmdpal-removing = 拡張機能を削除しています…

# src/ui/settings_window/command_palette.rs
cmdpal-failed = 拡張機能をインストールまたは削除できませんでした。

# src/ui/settings_window/command_palette.rs
cmdpal-reinstall = 再インストール

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands = Dock バンド

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands-caption = 各バンドは Command Palette の Dock 設定に表示されます。「Dock を編集」からピン留めし、配置を選んでください。

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands = バンドがありません

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands-description = バンドを追加して、プロバイダーの上限を Dock にピン留めします。

# src/ui/settings_window/command_palette.rs
cmdpal-add-band = バンドを追加

# src/ui/settings_window/command_palette.rs
cmdpal-band = バンド { $v0 }

# src/ui/settings_window/command_palette.rs
cmdpal-band-removed = バンドを削除しました

# src/ui/settings_window/command_palette.rs
cmdpal-remove-band = バンドを削除

# src/ui/settings_window/command_palette.rs
cmdpal-content-hint = Dock はバンドをタイトルとサブタイトルの 2 行で表示します。

# src/ui/settings_window/command_palette.rs
cmdpal-indicators-hint = 最大 2 つのクォータ：1 つならタイトルとサブタイトルを使い、2 つなら 1 行ずつ表示します。

# src/ui/popup_window/ui/cards.rs
tibo-banked-reset = Tibo Banked Reset™

# src/ui/popup_window/ui/cards.rs
banked-reset-credit = 保存済みリセット

# src/ui/popup_window/ui/cards.rs
before-when = { $when } まで

# src/ui/popup_window/ui/cards.rs
time-ago = { $time }前

# src/ui/popup_window/ui/cards.rs
new-codex-banked-reset-info = 新しいCodex保存済みリセット情報

# src/ui/popup_window/ui/cards.rs
a-possible-codex-reset-is-expected-before-when-within-countdown = Codex のリセットが { $when } までに行われる可能性があります（最大 { $countdown }）

# src/ui/popup_window/ui/cards.rs
label-possible-reset-before-when-within-countdown = { $label }: { $when } までにリセットの可能性（最大 { $countdown }）

# src/ui/popup_window/ui/cards.rs
time-late = { $time }遅延

# Floating usage panel
popup-floating = フローティングパネル
linux-popup-keep-open = 開いたままにする
linux-popup-keep-open-description = アプリの切り替え時にパネルを開いたままにします。Wayland では、パネルのヘッダーを右クリックし、デスクトップのウィンドウメニューに「最前面に表示」があれば選択してください。
linux-popup-unpin = パネルの固定を解除
popup-floating-description = パネルを開いたまま、ヘッダーをドラッグして位置やモニターを変更できます。
popup-always-on-top = 常に最前面
popup-always-on-top-description = パネルを他のアプリより手前に表示し、アプリを切り替えても開いたままにします。
popup-position = パネルの位置
popup-position-description = 位置は次回の起動時にも復元されます。
popup-reset-position = 位置をリセット
popup-placement = ポップアップの位置
popup-placement-description = 画面上でポップアップを開く位置です。自動では通知領域やタスクバーの近くに開きます。
popup-placement-auto = 自動
popup-placement-top-left = 左上
popup-placement-top-center = 上中央
popup-placement-top-right = 右上
popup-placement-bottom-left = 左下
popup-placement-bottom-center = 下中央
popup-placement-bottom-right = 右下
linux-popup-placement-description = 画面上でポップアップを開く位置です。
linux-popup-placement-wayland = Wayland ではウィンドウを開く位置をデスクトップが決めるため、この設定は X11 セッションでのみ有効です。
popup-drag-header = ドラッグして移動
popup-close = パネルを閉じる

show-popup-action-bar = ポップアップのアクションバーを表示
show-popup-action-bar-description = 通常のポップアップにアプリ名と操作ボタンを表示します。フローティングパネルでは常に表示されます。

# src/ui/settings_window/activation.rs
use-banked-resets-automatically = 保存済みリセットを自動で使う

# src/ui/settings_window/activation.rs
spends-a-banked-reset-shortly-before-it-expires = 保存済みリセットが失効する少し前に適用し、無駄にしないようにします。利用制限に解除するものがない間はスキップします。

# src/ui/settings_window/activation.rs
use-before-expiry = 失効前に使用

# src/ui/settings_window/activation.rs
how-long-before-a-banked-reset-expires-it-is-applied = 保存済みリセットを失効のどれくらい前に適用するか。

# src/ui/settings_window/providers/page.rs
automatic-resets = 自動リセット

# src/app/auto_reset.rs
banked-reset-applied-automatically = 保存済みリセットを自動で適用しました

# src/providers/instances.rs
this-provider-has-no-banked-resets = このプロバイダーには保存済みリセットがありません。

# src/app/auto_reset.rs
banked-reset-applies-in-minutes = { $minutes } 分後に保存済みリセットを適用します

# src/ui/settings_window/notifications.rs
before-an-automatic-reset = 自動リセットの前

# src/ui/settings_window/notifications.rs
warns-before-a-banked-reset-is-applied-automatically = 保存済みリセットを自動で適用する 10 分前に通知します。

# src/app/auto_reset.rs
apply-reset-now = 今すぐ適用

# src/app/auto_reset.rs
skip-automatic-reset = キャンセル

# src/app/auto_reset.rs
banked-reset-applied = 保存済みリセットを適用しました

# src/ui/settings_window/providers/page.rs
claude-other-account-needs-cli = 追加の Claude アカウントには Claude Code CLI が必要です。Claude アプリに内蔵されたコピーはアプリ自身のアカウントにしか使えません。
# src/surfaces/tray.rs
linux-no-tray-title = システムトレイが見つかりません

# src/surfaces/tray.rs
linux-no-tray-body = パネルに Codex Minibar を表示するには AppIndicator 拡張機能を有効にしてください。Codex Minibar をもう一度起動すると開きます。

# src/ui/settings_window/general.rs
start-at-login = ログイン時に起動

# src/ui/settings_window/general.rs
linux-popup-shortcut-description = デスクトップのキーボード設定でこのコマンドを実行するカスタムショートカットを追加すると、ポップアップを表示・非表示にできます。

# src/ui/settings_window/general.rs
copy-command = コマンドをコピー

# src/ui/settings_window/general.rs
command-copied = コマンドをコピーしました

# src/ui/settings_window/about.rs
linux-about-tagline = AI サブスクリプションの利用上限・リセット・支出をシステムトレイで確認できる、無料のオープンソース コンパニオン。

# src/ui/settings_window/advanced.rs
linux-save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = すべての設定を .toml ファイルに保存します。保存済みのキーはこのコンピューター上で暗号化されたままです。

# src/ui/settings_window/appearance.rs
linux-windows = システム

# src/ui/settings_window/appearance.rs
linux-windows-follows-your-system-accent = 「システム」はデスクトップのアクセントカラーに従います。

# src/ui/settings_window/appearance.rs
linux-windows-default = システムの既定

# src/ui/settings_window/appearance.rs
linux-popup-theme-description = ポップアップだけが変わります。設定画面は独自の見た目のままです。

# src/ui/settings_window/appearance.rs
linux-glide-transitions-in-the-popup-and-settings-windows-own-animation = ポップアップと設定で滑らかに切り替わります。デスクトップのアニメーション設定も尊重されます。

# src/ui/settings_window/providers/dialog.rs
linux-saved-in-windows-user-storage-never-in-the-settings-file = システムのキーリングの鍵で暗号化され、設定ファイルには保存されません。

# src/ui/settings_window/providers/dialog.rs
linux-credential-saved-in-windows-user-storage = 資格情報を保存しました（システムのキーリングで暗号化）。

# src/ui/settings_window/providers/dialog.rs
linux-api-key-saved-in-windows-user-storage = API キーを保存しました（システムのキーリングで暗号化）。

# src/ui/settings_window/providers/page.rs
linux-saved-in-windows-user-storage = システムのキーリングで暗号化

# src/ui/settings_window/general.rs
linux-applies-immediately-to-every-app-window-and-notification-auto-fol = すべての画面と通知に即座に適用されます。「自動」はシステムの言語に従います。

# src/ui/settings_window/providers/dialog.rs
linux-runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = 構成フォルダーを CLAUDE_CONFIG_DIR として、Claude Code 自身の { $name } ログインを実行します。ログインはそのフォルダーに残り、Claude Code によって最新の状態が保たれます。

# src/ui/settings_window/advanced.rs
linux-add-a-game-description = Steam から起動したゲームと、Steam や Heroic のライブラリにあるゲームは自動で検出されます。その他のプログラムはここで追加してください。
linux-popup-shortcut-native-description = デスクトップのキーボード設定に保存されます。変更はすぐに反映されます。
linux-popup-shortcut-choose = ショートカットを設定
linux-popup-shortcut-dialog-hint = 使用したいキーの組み合わせを押してください。デスクトップのキーボード設定にカスタムショートカットとして保存されます。
linux-popup-shortcut-needs-modifier = Ctrl、Alt、Super のいずれかを含めるか、F13～F24 を使用してください。
linux-popup-shortcut-save-failed = デスクトップがショートカットを受け付けませんでした。再試行するか、キーボード設定でコマンドを追加してください。
# src/ui/settings_window/providers.rs
linux-reads-subscription-quota-from-your-existing-official-agy-windows = 既存の公式 agy サインインからサブスクリプション クォータを読み取ります。
linux-folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = agy 実行ファイルのフォルダー。自動的に検索されるようにするには、空のままにします。

linux-folder-with-grok-cli = grok 実行ファイルがあるフォルダー。空欄にすると自動検索します。
linux-folder-with-command-code-cli = command-code または cmd があるフォルダー。空欄にすると自動検索します。

usage-currency = 使用料金の通貨
usage-currency-description = 過去の使用量を含む料金を最新の利用可能な為替レートで表示します。
currency-unavailable = レート未取得：USDで表示
currency-cached = 保存済みレート
currency-latest = 最新レート
currency-usd = 料金の通貨：USD
currency-daily-cost = 選択した通貨での1日の料金
currency-cost-by-model = モデル別料金
no-matching-currencies = 一致する通貨がありません
currency-symbol = 通貨記号
currency-symbol-description = 入力したとおりにスペースも含めて表示されます。空欄にすると既定の記号を使います。
currency-symbol-position = 記号の位置
currency-symbol-before = 金額の前
currency-symbol-after = 金額の後
currency-source = 為替レート提供: Exchange Rate API
reads-workbuddy-token-history-from-your-local-workbuddy-transcripts = ローカルの WorkBuddy セッションログからトークン履歴を読み取ります。

freebuff-daily-hours = 1 日の利用時間
freebuff-wallet = ウォレット
freebuff-cli-folder = Freebuff CLI フォルダー
freebuff-cli-folder-description = Freebuff の実行ファイルがあるフォルダーです。空欄にすると自動で検索します。
freebuff-sign-in-found = このデバイスで Freebuff のサインインが見つかりました。
freebuff-sign-in-required = Freebuff を開いてサインインしてください。
freebuff-runtime-description = Freebuff アカウントから 1 日の時間とウォレット残高を読み取ります。
freebuff-sign-in-rejected = Freebuff がサインインを拒否しました。Freebuff でもう一度サインインしてください。
freebuff-keychain-unavailable = システムの資格情報ストアから Freebuff のトークンを読み取れませんでした。
freebuff-quota-unavailable = Freebuff はこのアカウントの利用枠を報告しませんでした。

muse-cli-folder = Muse Code CLI フォルダー
muse-cli-folder-description = muse ランチャーを含むフォルダー。空欄にすると自動で検索します。
muse-sign-in-found = このデバイスで Muse Code のサインインが見つかりました。
muse-sign-in-required = `muse login` を実行して Muse Code にサインインしてください。
muse-runtime-description = Muse Code CLI のサインインから、Muse Code のプラン、5 時間と週間の使用量、トークン履歴を読み取ります。
muse-sign-in-rejected = Muse Code がサインインを拒否しました。もう一度 `muse login` を実行してください。
muse-device-login-required = Muse Code にはデバイスでのサインインが必要です。もう一度 `muse login` を実行してください。
muse-keychain-unavailable = システムの資格情報ストアから Muse Code のトークンを読み取れませんでした。
muse-payment-required = Muse Code には支払い方法が必要です。dev.meta.ai で請求の設定を完了してください。
muse-no-subscription = このサインインには有効な Muse Code サブスクリプションがありません。

add-activation-provider-in-providers-first = 先に「プロバイダー」で Codex、Claude、または Antigravity を追加してください。
quota-pool = クォータプール
both = 両方
provider-pool-label = { $provider } · { $pool }
automatic-activation-pool = 自動アクティベーション · { $pool }

quota-history = 使用枠の履歴
quota-history-reset = リセットを検出
quota-history-before = リセット前 { $value }
quota-history-since = { $when } から変化なし
quota-history-gap = 測定データなし
quota-zoom-in = 拡大
quota-zoom-out = 縮小
quota-zoom-help = ホイールで拡大・縮小、ドラッグで移動、ダブルクリックでズーム切り替え。
quota-history-summary = 平均使用率 { $average }% · { $total } 期間中 { $hits } 回上限に到達
quota-history-summary-left = 平均残量 { $average }% · { $total } 期間中 { $hits } 回上限に到達

taskbar-hover = ウィジェット
taskbar-hover-description = ホーム、プロバイダーのタブ、タスクバーのウィジェットにカーソルを合わせたときに表示するカードを選択します。

account-group = アカウントグループ
group-overview = 概要
account-group-hint = このプロバイダーで選択したアカウントの上限を合算します。
create-account-group = グループを作成
account-group-required = グループ名を入力し、利用可能なアカウントを 1 つ以上選択してください。
account-group-exists = このプロバイダーには同じ名前のグループが既にあります。
disband-account-group = グループを解散
disband-account-group-confirm = グループ「{$name}」を削除します。{$count} 件のアカウントは設定と使用履歴を保持したまま個別に利用できます。このグループに紐づくウィジェットは無効になります。
account-group-disbanded = グループ「{$name}」を解散しました
account-group-shared = 共有（デフォルト）
account-group-standalone = 個別
show-group-on-home = ホームにグループ概要を表示
show-group-on-home-hint = このグループ内のすべてのアカウントの合計上限をホームタブに表示します。
combine-group-in-usage = 使用状況でグループをまとめる
combine-group-in-usage-hint = ホームの使用状況ウィジェットと使用状況タブで、このグループのアカウントを1つの項目に合算します。
show-account-individually-on-home = このアカウントをホームに個別表示
show-account-individually-on-home-hint = グループ概要と並べて、または代わりにこのアカウントの個別カードをホームに追加します。

home-widgets = ホームウィジェット
home-widgets-hint = ウィジェットをホームへドラッグして追加、またはここへ戻して削除します。
home-widgets-hint-wayland = ウィジェットをクリックしてホームに追加、またはホーム上の × で削除します。
home-widget-added = 追加済み
home-widget-remove = ホームから削除
home-widget-drop-to-add = ここにドロップしてホームに追加
home-widget-drop-to-remove = ここにドロップしてホームから削除
home-widget-sample = サンプル
home-empty-title = ホームは空です
home-empty-hint = ホームを編集して、有効なプロバイダーのウィジェットを追加します。

# src/providers/registry.rs (beta providers)
beta = ベータ
beta-provider-tooltip = Minibar に新しく追加され、まだ多くのアカウントで検証されていません。おかしな点があれば GitHub で報告してください。
premium-requests = プレミアム リクエスト
chat = チャット
mcp-tools = MCP
edit-predictions = 編集予測
github-token = GitHub トークン
minibar-forgets-the-saved-token-of-name-copilot = Minibar は { $v0 } の保存済みトークンを削除します。エディターの Copilot サインインがあれば引き続き動作します。
minibar-forgets-the-saved-key-of-name = Minibar は { $v0 } の保存済みキーを削除します。
api-key-from-the-environment = 環境変数の API キー
copilot-editor-sign-in = エディターの Copilot サインイン
zed-sign-in = Zed エディターのサインイン
copilot-provider-description = エディターの Copilot サインインまたは GitHub トークンから、Copilot のプレミアム リクエストとチャットの利用枠を読み取ります。
zai-provider-description = API キーで Z.ai GLM Coding Plan の 5 時間・週間・MCP の利用枠を読み取ります。
kimi-provider-description = Kimi Code の API キーで、Kimi Code の 5 時間・週間・月間の利用枠を読み取ります。
deepseek-provider-description = API キーで DeepSeek API の残高を読み取ります。
zed-provider-description = Zed エディターのサインインから、Zed の編集予測とプランを読み取ります。
needs-a-copilot-sign-in-or-a-github-token = Copilot のサインインまたは GitHub トークンが必要です
needs-a-github-token = GitHub トークンが必要です
sign-in-to-zed-first = 先に Zed にサインインしてください
using-the-zed-editor-sign-in = Zed エディターのサインインを使用中
using-the-copilot-sign-in-from-your-editor = エディターの Copilot サインインを使用中
using-an-api-key-from-the-environment = 環境変数の API キーを使用中
optional-only-needed-without-a-copilot-sign-in-in-your-editor = 任意。エディターで Copilot にサインインしていない場合のみ必要です。
add-the-api-key-of-the-account-to-track-or-set-env = 追跡するアカウントの API キーを追加するか、Minibar を起動する前に { $env } を設定してください。
found-a-copilot-sign-in-on-this-pc = この PC で Copilot のサインインが見つかりました。
not-found-sign-in-to-copilot-in-your-editor-or-add-a-token-later = 見つかりません。エディターで Copilot にサインインするか、後で GitHub トークンを追加してください。
found-an-api-key = API キーが見つかりました。
add-its-api-key-in-providers-after-setup = セットアップ後に「プロバイダー」で API キーを追加してください。
found-a-zed-sign-in-on-this-pc = この PC で Zed のサインインが見つかりました。
not-found-sign-in-to-zed-before-enabling-it = 見つかりません。有効にする前に Zed にサインインしてください。
daily-requests = 1日のリクエスト
tokens-per-minute = トークン / 分
groq-provider-description = APIキーを使ってGroqCloudからモデル別の1日リクエスト数と1分あたりのトークン制限ヘッダーを読み取ります（更新ごとに1リクエスト消費します）。
groq-model = モデル
groq-model-description = レート制限ヘッダーを取得するモデル。空欄の場合は llama-3.1-8b-instant。
github-cli-sign-in = GitHub CLI サインイン
using-github-cli-sign-in = GitHub CLI のサインインを使用中
kimi-code-cli-sign-in = Kimi Code CLI サインイン
using-kimi-code-cli-sign-in = Kimi Code CLI のサインインを使用中
optional-only-needed-without-kimi-cli-or-env = 任意。Kimi Code CLI サインインや KIMI_CODE_API_KEY がない場合のみ必要です。
