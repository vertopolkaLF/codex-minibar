### Codex Minibar application messages.
### English source; per-message fallback. Keep $parameters unchanged.

# src/providers/registry.rs
luna-reserve = Резерв Luna

# src/quota/limits.rs
on-pace = В норме

# src/quota/limits.rs
delta-in-deficit = Дефицит { $delta }%

# src/quota/limits.rs
delta-in-reserve = Запас { $delta }%

# src/surfaces/notifications.rs
msg-5-hour-limit-started = 5-часовой лимит активирован

# src/surfaces/notifications.rs
msg-5-hour-limit-reset-and-activated = 5-часовой лимит сброшен и активирован

# src/surfaces/notifications.rs
msg-5-hour-limit-reset = 5-часовой лимит сброшен

# src/surfaces/notifications.rs
weekly-limit-reset = Недельный лимит сброшен

# src/surfaces/notifications.rs
name-5-hour = { $name }: 5 часов

# src/surfaces/notifications.rs
label-limit-is-low = Остаток лимита «{ $label }» низкий

# src/ui/popup_window/formatting.rs
expired-at-time = истёк в { $time }

# src/ui/popup_window/formatting.rs
expired-at-time-6c39ff = истёк в { $time } { $v0 }

# src/ui/popup_window/state.rs
never = Никогда

# src/ui/popup_window/formatting.rs
unlimited = Без ограничений

# src/ui/popup_window/ui/activity.rs
unavailable = Недоступно

# src/ui/popup_window/formatting.rs
days-d-hours-h = { $days } д { $hours } ч

# src/ui/popup_window/formatting.rs
days-d = { $days } д

# src/ui/popup_window/formatting.rs
hours-h-minutes-m = { $hours } ч { $minutes } мин

# src/ui/popup_window/formatting.rs
hours-h = { $hours } ч

# src/ui/popup_window/formatting.rs
minutes-m = { $minutes } мин

# src/ui/popup_window/formatting.rs
waiting-for-first-update = Ожидание первого обновления

# src/ui/popup_window/formatting.rs
just-now = только что

# src/ui/popup_window/formatting.rs
seconds-seconds-ago = { $seconds } с назад

# src/ui/popup_window/formatting.rs
minutes-ago = { $v0 } мин назад

# src/ui/popup_window/formatting.rs
updated-elapsed = Обновлено { $elapsed }

# src/ui/popup_window/state.rs
the-request-timed-out-try-refreshing-again = Время ожидания запроса истекло. Попробуйте обновить ещё раз.

# src/ui/popup_window/state.rs
the-secure-connection-could-not-be-verified-see-log-for-details = Не удалось проверить защищённое соединение. Подробности — в журнале.

# src/ui/popup_window/state.rs
the-provider-closed-the-connection-try-refreshing-again = Провайдер закрыл соединение. Попробуйте обновить ещё раз.

# src/ui/popup_window/state.rs
the-provider-s-address-could-not-be-resolved-check-your-connectio = Не удалось определить адрес провайдера. Проверьте подключение.

# src/ui/popup_window/state.rs
could-not-connect-to-the-provider-check-your-connection-and-try-a = Не удалось подключиться к провайдеру. Проверьте подключение и повторите попытку.

# src/ui/popup_window/state.rs
the-management-key-was-rejected-update-it-in-settings = Ключ управления отклонён. Обновите его в настройках.

# src/ui/popup_window/state.rs
authentication-failed-sign-in-again-or-update-the-provider-key = Ошибка авторизации. Войдите снова или обновите ключ провайдера.

# src/ui/popup_window/state.rs
access-denied-by-the-provider-http-403 = Провайдер отказал в доступе (HTTP 403).

# src/ui/popup_window/state.rs
too-many-requests-wait-a-few-minutes-before-refreshing-again = Слишком много запросов. Подождите несколько минут перед обновлением.

# src/ui/popup_window/state.rs
the-provider-is-temporarily-unavailable-try-again-later = Провайдер временно недоступен. Повторите попытку позже.

# src/ui/popup_window/state.rs
the-provider-rejected-the-request-see-log-for-details = Провайдер отклонил запрос. Подробности — в журнале.

# src/ui/popup_window/state.rs
the-requested-resource-was-not-found-see-log-for-details = Запрошенный ресурс не найден. Подробности — в журнале.

# src/ui/popup_window/state.rs
the-provider-returned-an-unexpected-response-try-refreshing-again = Провайдер вернул неожиданный ответ. Попробуйте обновить ещё раз.

# src/ui/popup_window/state.rs
the-request-failed-see-log-for-details = Запрос не выполнен. Подробности — в журнале.

# src/ui/popup_window/ui/activity.rs
input = Вход

# src/ui/popup_window/ui/activity.rs
cache = Кэш

# src/ui/popup_window/ui/usage.rs
output = Выход

# src/ui/popup_window/ui/activity.rs
input-uncached = Вход без кэша

# src/ui/popup_window/ui/usage.rs
cached-input = Кэшированный вход

# src/ui/popup_window/ui/activity.rs
value-partially-priced = { $value } (неполная стоимость)

# src/ui/popup_window/ui/activity.rs
could-not-load-model-data-error = Не удалось загрузить данные моделей: { $error }

# src/ui/popup_window/ui/activity.rs
usage-activity = Активность использования

# src/ui/popup_window/ui/activity.rs
waiting-for-cursor-s-usage-export-refresh-to-retry = Ожидание экспорта использования Cursor. Обновите, чтобы повторить попытку.
grok-build-waiting-for-export = Ожидание экспорта использования Grok Build. Обновите, чтобы повторить попытку.

# src/ui/popup_window/ui/activity.rs
model-data-unavailable = Данные моделей недоступны

# src/ui/popup_window/ui/activity.rs
loading-models = Загрузка моделей…

# src/ui/popup_window/ui/tooltip.rs
no-model-data = Нет данных моделей

# src/ui/popup_window/ui/activity.rs
no-usage-data = Нет данных использования

# src/ui/popup_window/ui/activity.rs
no-series-selected = Не выбраны ряды данных

# src/ui/popup_window/ui/activity.rs
no-tokens-in-this-period = В этом периоде нет токенов категории «{ $v0 }»

# src/ui/popup_window/ui/activity.rs
loading-model-breakdown = Загрузка разбивки по моделям

# src/ui/popup_window/ui/activity.rs
group-tokens-or-cost-by-model = Группировать токены или расходы по моделям

# src/ui/popup_window/ui/usage.rs
model = Модель

# src/ui/popup_window/ui/usage.rs
project = Проект

# src/usage/overview.rs
unknown-project = Неизвестный проект
active-threads = Активные треды
no-active-threads = Нет активных тредов
checking-threads = Поиск активных тредов…

# src/ui/popup_window/ui/usage.rs
no-project-usage = Нет данных по проектам за этот период

# src/ui/popup_window/ui/usage.rs
tokens = Токены

# src/ui/popup_window/ui/usage.rs
cost = Расход

# src/ui/popup_window/ui/activity.rs
no-cost-data-for-this-period = Нет данных расходов за этот период

# src/ui/popup_window/ui/activity.rs
no-token-data-for-this-period = Нет данных токенов за этот период

# src/ui/popup_window/ui/activity.rs
daily-cost-in-usd = Расход по дням в USD

# src/ui/popup_window/ui/activity.rs
daily-token-volume = Объём токенов по дням

# src/ui/popup_window/ui/activity.rs
of-total-models-scroll-for-more = { $v0 }–{ $v1 } из { $total } моделей · Прокрутите, чтобы увидеть остальные

# src/ui/popup_window/ui/activity.rs
cost-usd-by-model = Расход (USD) по моделям

# src/ui/popup_window/ui/activity.rs
tokens-by-model = Токены по моделям

# src/settings.rs
today = Сегодня

# src/ui/popup_window/ui/activity.rs
last-period-days = Последние { $period } дн.

# src/ui/popup_window/ui/activity.rs
no-data = Нет данных

# src/ui/popup_window/ui/cards.rs
loading-usage-statistics = Загрузка статистики использования…

# src/ui/popup_window/ui/cards.rs
available-balance = Доступный баланс

# src/ui/popup_window/ui/cards.rs
resets-in = До сброса

# src/ui/popup_window/ui/cards.rs
session-not-started = Не начата

# src/ui/popup_window/ui/cards.rs
expires-in = До истечения

# src/ui/popup_window/ui/cards.rs
usage = Расход:

# src/ui/settings_window/providers/page.rs
remove-key = Удалить ключ

# src/ui/popup_window/ui/cards.rs
msg-1-banked-reset = 1 запасной сброс

# src/ui/popup_window/ui/cards.rs
count-banked-resets = { $count ->
    [one] { $count } сброс
    [few] { $count } сброса
   *[many] { $count } сбросов
    }

# src/ui/popup_window/ui/cards.rs
available-to-use = Можно использовать

# src/ui/popup_window/ui/cards.rs
no-expiration-date = Без срока действия

# src/ui/popup_window/ui/cards.rs
banked-reset = Запасной сброс { $v0 }

# src/ui/popup_window/ui/cards.rs
codex-limits = Лимиты Codex

# src/ui/popup_window/ui/cards.rs
open-announcement-source = Открыть источник объявления

# src/ui/popup_window/ui/cards.rs
source-not-provided = Источник не указан

# src/ui/popup_window/ui/cards.rs
tibo-reset = Сброс Tibo™

# src/ui/settings_window/customize.rs
home = Главная

# src/ui/popup_window/ui/usage.rs
usage-0bb186 = Использование

# src/ui/popup_window/ui/footer.rs
settings = Настройки

# src/ui/popup_window/ui/footer.rs
install-update = Установить обновление

# src/ui/popup_window/ui/footer.rs
refreshing-limits-and-usage = Обновление лимитов и использования…

# src/ui/popup_window/ui/footer.rs
updated = Обновлено{ " " }

# src/ui/popup_window/ui/footer.rs
refresh-last-updated-relative = Обновить | Последнее обновление: { $relative }
refresh-provider = Обновить { $provider }

# src/ui/popup_window/ui/footer.rs
popup-pin = Закрепить поверх окон и не закрывать
popup-unpin = Открепить и закрывать при потере фокуса

# src/ui/popup_window/ui/home.rs
edit-home = Изменить главную
home-card-layout = Вид
home-card-layout-cards = Карточки
home-card-layout-lines = Строки
home-card-layout-rings = Кольца
home-card-layout-tiles = Плитки
home-card-layout-classic = Классика
drag-to-reorder = Перетащите, чтобы изменить порядок

# src/ui/popup_window/ui/home.rs
drop-here = Перетащите сюда

# src/ui/settings_window/general.rs
usage-stats = Статистика использования

# src/ui/popup_window/ui/usage.rs
loading-usage = Загрузка использования…

# src/ui/settings_window/window.rs
update-failed = Ошибка обновления

# src/ui/popup_window/ui/root.rs
something-went-wrong = Что-то пошло не так

# src/ui/popup_window/ui/root.rs
no-providers-enabled = Нет включённых провайдеров

# src/ui/popup_window/ui/root.rs
turn-one-on-in-settings-providers = Включите провайдера в разделе «Настройки > Провайдеры».

# src/ui/popup_window/ui/root.rs
sign-in-again-to-keep-limits-updating = Войдите снова, чтобы продолжить обновление лимитов.

# src/ui/settings_window/providers/page.rs
sign-in-again = Войти снова

# src/ui/popup_window/ui/tooltip.rs
total = Всего

# src/ui/popup_window/ui/usage.rs
enable-a-provider-in-settings-and-include-it-in-usage-stats-to-se = Включите провайдера в настройках и добавьте его в статистику использования, чтобы видеть локальное использование API.

# src/ui/popup_window/ui/usage.rs
hourly-cost = Расход по часам

# src/ui/popup_window/ui/usage.rs
hourly-processed-tokens = Обработанные токены по часам

# src/ui/popup_window/ui/usage.rs
no-activity-in-this-range = Нет активности за этот период

# src/ui/popup_window/ui/usage.rs
day = День

# src/ui/popup_window/ui/usage.rs
breakdown = Разбивка

# src/ui/popup_window/ui/usage.rs
totals = Итоги

# src/ui/popup_window/ui/usage.rs
processed-tokens = Обработанные токены

# src/ui/popup_window/ui/usage.rs
uncached-input = Вход без кэша

# src/ui/popup_window/ui/usage.rs
cache-savings = Экономия кэша

# src/ui/popup_window/ui/usage.rs
share = Доля

# src/ui/popup_window/ui/usage.rs
hour = Час

# src/usage/overview.rs
sat = Сб

# src/usage/overview.rs
sun = Вс

# src/providers/registry.rs
msg-5h-session = Сессия 5 ч

# src/providers/registry.rs
weekly = Неделя

# src/ui/popup_window/ui/activity.rs
split-type = Тип

# src/ui/popup_window/ui/activity.rs
split-by-token-type = Разбить столбцы по типу токенов

# src/providers/registry.rs
cursor-models = Модели Cursor

# src/ui/settings_window/tray.rs
other-models = Другие модели

# src/providers/registry.rs
all-models = Все модели

# src/ui/settings_window/tray.rs
grok-bot = Бот Grok

# src/providers/registry.rs
monthly = Месяц

# src/providers/registry.rs
spending-limit = Лимит расходов

# src/providers/registry.rs
gemini = Gemini

# src/providers/registry.rs
claude-gpt = Claude + GPT

# src/providers/registry.rs
gemini-5h = Gemini 5 ч

# src/providers/registry.rs
gemini-weekly = Gemini неделя

# src/providers/registry.rs
claude-gpt-5h = Claude + GPT 5 ч

# src/providers/registry.rs
claude-gpt-weekly = Claude + GPT неделя

# src/providers/registry.rs
credits = Кредиты

# src/providers/registry.rs
monthly-credits = Кредиты за месяц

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
banked-resets = Запасные сбросы

# src/providers/registry.rs
usage-stats-7b9e1a = Статистика использования

# src/providers/registry.rs
spending = Расходы

# src/settings.rs
separate-tabs = Отдельные вкладки

# src/settings.rs
grouped-switcher = Группы с переключателем

# src/settings.rs
grouped-all-accounts = Группы со всеми аккаунтами

# src/settings.rs
openrouter-account = Аккаунт OpenRouter

# src/settings.rs
yesterday = Вчера

# src/settings.rs
history-retention-must-be-between-1-and-365-days = Срок хранения истории должен быть от 1 до 365 дней

# src/settings.rs
session-low-usage-threshold-must-be-between-1-and-99-percent = Порог остатка сессионного лимита должен быть от 1 до 99 процентов

# src/settings.rs
weekly-low-usage-threshold-must-be-between-1-and-99-percent = Порог остатка недельного лимита должен быть от 1 до 99 процентов

# src/ui/settings_window/about.rs
check-github-for-a-new-version = Проверить новую версию на GitHub

# src/ui/settings_window/about.rs
checking-for-updates = Проверка обновлений…

# src/ui/settings_window/about.rs
you-re-up-to-date = Установлена последняя версия

# src/ui/settings_window/about.rs
update-available = Доступно обновление { $v0 }

# src/ui/settings_window/about.rs
installing-update = Установка обновления…

# src/ui/settings_window/about.rs
couldn-t-check-for-updates = Не удалось проверить обновления

# src/ui/settings_window/about.rs
version = Версия { $v0 }

# src/ui/settings_window/about.rs
about-tagline = Бесплатный open-source помощник для отслеживания лимитов, сбросов и расходов AI-подписок прямо в трее Windows.

# src/ui/settings_window/about.rs
a-new-release-is-ready-to-install = Новая версия готова к установке.

# src/ui/settings_window/about.rs
what-s-new = Что нового

# src/ui/settings_window/about.rs
update = Обновить

# src/ui/settings_window/about.rs
check-for-updates = Проверить обновления

# src/ui/settings_window/about.rs
check-for-updates-on-startup = Проверять обновления при запуске

# src/ui/settings_window/about.rs
notify-when-a-new-version-is-found = Уведомлять о новой версии

# src/ui/settings_window/about.rs
github = GitHub

# src/ui/settings_window/about.rs
source-code = Исходный код

# src/ui/settings_window/about.rs
releases = Версии

# src/ui/settings_window/about.rs
see-what-s-new = Посмотреть изменения

# src/ui/settings_window/about.rs
report-an-issue = Сообщить о проблеме

# src/ui/settings_window/about.rs
found-a-bug = Нашли ошибку?

# src/ui/settings_window/about.rs
author = Автор

# src/ui/settings_window/onboarding.rs
updates = Обновления

# src/ui/settings_window/about.rs
resources = Ресурсы

# src/usage/overview.rs
mon = Пн

# src/usage/overview.rs
tue = Вт

# src/usage/overview.rs
wed = Ср

# src/usage/overview.rs
thu = Чт

# src/usage/overview.rs
fri = Пт

# src/ui/settings_window/activation.rs
every-day = Каждый день

# src/ui/settings_window/activation.rs
weekdays = Будни

# src/ui/settings_window/activation.rs
weekends = Выходные

# src/ui/settings_window/activation.rs
no-days = Дни не выбраны

# src/ui/settings_window/onboarding.rs
start-5-hour-sessions-automatically = Автоматически начинать 5-часовые сессии

# src/ui/settings_window/activation.rs
starts-a-new-session-as-soon-as-a-window-is-available-instead-of = Начинает новую сессию, как только доступен лимит, не дожидаясь первого запроса. Каждый аккаунт использует собственную авторизацию.

# src/ui/settings_window/activation.rs
add-codex-or-claude-in-providers-first = Сначала добавьте Codex или Claude в разделе «Провайдеры».

# src/ui/settings_window/activation.rs
off-in-providers = Выключен в разделе «Провайдеры»

# src/ui/settings_window/activation.rs
quiet-periods = Тихие периоды

# src/ui/settings_window/activation.rs
don-t-auto-start-sessions-during-these-times = Не начинать сессии автоматически в это время.

# src/ui/settings_window/providers/dialog.rs
add = Добавить

# src/ui/settings_window/activation.rs
all-day = Весь день

# src/ui/settings_window/activation.rs
from = С

# src/ui/settings_window/activation.rs
until = До

# src/ui/settings_window/activation.rs
scheduled-activations = Активации по расписанию

# src/ui/settings_window/activation.rs
start-a-5-hour-session-at-a-set-time = Начинать 5-часовую сессию в заданное время.

# src/ui/settings_window/activation.rs
time = Время

# src/ui/settings_window/activation.rs
turn-on-codex-or-claude-in-providers-first-with-a-config-folder-l = Сначала включите Codex, Claude или Antigravity в разделе «Провайдеры».

# src/ui/settings_window/activation.rs
no-quiet-periods-yet = Тихих периодов пока нет.

# src/ui/settings_window/activation.rs
no-scheduled-activations-yet = Активаций по расписанию пока нет.

# src/ui/settings_window/activation.rs
unknown-provider = Неизвестный провайдер

# src/ui/settings_window/activation.rs
remove-quiet-period = Удалить тихий период

# src/ui/settings_window/activation.rs
remove-activation = Удалить активацию

# src/ui/settings_window/tray.rs
provider = Провайдер

# src/ui/settings_window/activation.rs
days = Дни

# src/ui/settings_window/advanced.rs
export-settings = Экспорт настроек

# src/ui/settings_window/advanced.rs
save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = Сохранить все настройки в файл .toml. Сохранённые ключи останутся в хранилище пользователя Windows.

# src/ui/settings_window/advanced.rs
export = Экспортировать

# src/ui/settings_window/advanced.rs
import-settings = Импорт настроек

# src/ui/settings_window/advanced.rs
replace-the-current-settings-with-a-previously-exported-file = Заменить текущие настройки ранее экспортированным файлом.

# src/ui/settings_window/advanced.rs
import = Импортировать

# src/ui/settings_window/advanced.rs
clear-usage-data = Очистить данные использования

# src/ui/settings_window/advanced.rs
delete-the-collected-usage-history-it-is-rebuilt-from-local-provi = Удалить собранную историю использования. При следующем сканировании она будет восстановлена из локальных журналов провайдеров.

# src/ui/settings_window/advanced.rs
clear = Очистить

# src/ui/settings_window/advanced.rs
usage-data-clear-failed = Не удалось очистить данные использования

# src/ui/settings_window/advanced.rs
the-background-worker-is-unavailable = Фоновый обработчик недоступен.

# src/ui/settings_window/advanced.rs
usage-data-cleared = Данные использования очищены.

# src/ui/settings_window/advanced.rs
reset-all-settings = Сбросить все настройки

# src/ui/settings_window/advanced.rs
restore-every-default-and-start-the-welcome-flow-again = Восстановить значения по умолчанию и снова открыть первоначальную настройку.

# src/ui/settings_window/advanced.rs
reset = Сбросить

# src/ui/settings_window/advanced.rs
backup = Резервная копия

# src/ui/settings_window/advanced.rs
data = Данные

# src/ui/settings_window/advanced.rs
rendering = Отрисовка

# src/ui/settings_window/advanced.rs
software-rendering = Программная отрисовка

# src/ui/settings_window/advanced.rs
software-rendering-description = Отрисовывать окна на процессоре, а не на видеокарте. Помогает, когда игра полностью загружает GPU; анимации могут стать менее плавными.

# src/ui/settings_window/advanced.rs
settings-exported = Настройки экспортированы.

# src/ui/settings_window/advanced.rs
settings-export-failed = Не удалось экспортировать настройки

# src/ui/settings_window/advanced.rs
settings-imported = Настройки импортированы.

# src/ui/settings_window/advanced.rs
settings-import-failed = Не удалось импортировать настройки

# src/ui/settings_window/advanced.rs
settings-reset-failed = Не удалось сбросить настройки

# src/ui/settings_window/advanced.rs
reset-all-settings-bbfe66 = Сбросить все настройки?

# src/ui/settings_window/advanced.rs
every-setting-returns-to-its-default-and-the-welcome-flow-opens-a = Все настройки вернутся к значениям по умолчанию, и откроется первоначальная настройка. Сохранённые ключи и данные использования останутся.

# src/ui/settings_window/troubleshoot.rs
cancel = Отмена
use-reset = Использовать сброс
use-reset-short = Использовать
reset-using = Применение…
reset-confirm-message = Использовать один накопленный сброс для этого аккаунта? Доступные лимиты будут сброшены. Это действие нельзя отменить.
reset-confirm-selected = Использовать «{ $name }»? Покрываемые им лимиты будут сброшены. Это действие нельзя отменить.
reset-applied = Сброс применён. Доступные лимиты обнулены.
reset-nothing-to-reset = Сейчас нечего сбрасывать.
reset-no-credit = Доступных сбросов не осталось.
reset-already-redeemed = Этот сброс уже использован.
reset-unconfirmed = Не удалось подтвердить сброс. Повторите попытку, чтобы проверить тот же запрос.
reset-applied-refresh-failed = Сброс применён, но новые лимиты не удалось загрузить. Нажмите «Обновить» для проверки.
reset-in-progress = Сброс для этого аккаунта уже выполняется.
reset-cooldown = Сбросы временно недоступны. Попробуйте позже.
reset-rate-limited = Слишком много запросов сброса. Попробуйте позже.
reset-sign-in-again = Войдите в Claude заново, чтобы использовать сбросы.
reset-cli-login-required = Для сброса используйте вход в Claude CLI для этого же аккаунта.
reset-invalid-grant = Claude вернул некорректный накопленный сброс.

# src/ui/settings_window/appearance.rs
windows = Windows

# src/ui/settings_window/appearance.rs
light = Светлая

# src/ui/settings_window/appearance.rs
dark = Тёмная

# src/ui/settings_window/appearance.rs
color-theme = Тема оформления

# src/ui/settings_window/appearance.rs
applies-to-settings-the-popup-and-its-tray-menu = Применяется к настройкам, всплывающему окну и меню трея.

# src/ui/settings_window/appearance.rs
accent-color = Акцентный цвет

# src/ui/settings_window/appearance.rs
windows-follows-your-system-accent = Windows использует системный акцентный цвет.

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/appearance.rs
font = Шрифт

# src/ui/settings_window/appearance.rs
any-font-installed-on-this-pc = Любой шрифт, установленный на этом компьютере.
no-matching-fonts = Нет подходящих шрифтов

# src/ui/settings_window/appearance.rs
windows-default = По умолчанию Windows

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/appearance.rs

# src/ui/settings_window/tray.rs
monochrome = Монохромные

# src/ui/settings_window/appearance.rs
time-format = Формат времени

# src/ui/settings_window/appearance.rs
msg-12-hour = 12 часов

# src/ui/settings_window/appearance.rs
msg-24-hour = 24 часа

# src/ui/settings_window/appearance.rs
popup-background = Фон всплывающего окна
popup-theme = Тема всплывающего окна
popup-theme-description = Меняет только всплывающее окно. Настройки сохраняют вид Windows.
popup-theme-fluent = Fluent
popup-theme-vercel = Vercel
popup-theme-built-in = Встроенная
popup-theme-vscode = Тема VS Code
vscode-themes = Темы VS Code
vscode-themes-description = Цветовые темы Visual Studio Code для всплывающего окна: найдите тему в Open VSX или импортируйте файл .vsix или .json.
import-theme = Импортировать тему
importing-theme = Импорт…
remove-theme = Удалить тему
browse-open-vsx = Каталог Open VSX
browse-open-vsx-description = Поиск и установка цветовых тем из каталога open-vsx.org
search-color-themes = Поиск цветовых тем
open-vsx-search = Найти
open-vsx-browse = Обзор
open-vsx-searching = Поиск…
no-themes-found = Цветовые темы не найдены
open-vsx-load-failed = Не удалось загрузить темы из Open VSX
open-vsx-retry = Повторить
open-vsx-preview-loading = Загрузка предпросмотра…
open-vsx-preview-hint = Нажмите на тему, чтобы посмотреть её во всплывающем окне. «Установить» сохранит весь набор, а кнопка загрузки у темы — только её.
open-vsx-preview-empty = Это расширение не содержит цветовых тем
open-vsx-install = Установить
open-vsx-install-one = Установить только эту тему
open-vsx-installed = Установлено
open-vsx-installing = Установка…
theme-installed = Тема установлена
theme-install-failed = Не удалось установить тему
theme-remove-failed = Не удалось удалить тему

# src/ui/settings_window/appearance.rs
acrylic = Акрил

# src/ui/settings_window/appearance.rs
mica = Mica

# src/ui/settings_window/appearance.rs
solid = Сплошной

# src/ui/settings_window/appearance.rs
bottom-bar-size = Размер нижней панели

# src/ui/settings_window/appearance.rs
comfortable = Просторный

# src/ui/settings_window/appearance.rs
compact = Компактный

# src/ui/settings_window/appearance.rs
popup-corner-radius = Радиус углов всплывающего окна
popup-borders = Границы
popup-borders-description = Выберите, какие части всплывающего окна обводить
popup-card-borders = Карточки и элементы управления
popup-window-border = Граница окна
popup-theme-contrast = Контраст
popup-theme-contrast-description = Усиливает или ослабляет текст и обводки тем VS Code
popup-theme-tint = Тонировка
popup-theme-tint-description = Насколько фон темы перекрывает стекло Mica или Acrylic

# src/ui/settings_window/appearance.rs
animation-effects = Эффекты анимации

# src/ui/settings_window/appearance.rs
glide-transitions-in-the-popup-and-settings-windows-own-animation = Плавные переходы во всплывающем окне и настройках. Также учитывается системная настройка анимации Windows.

# src/ui/settings_window/appearance.rs
popup = Всплывающее окно

# src/ui/settings_window/appearance.rs
motion = Анимация

# src/ui/settings_window/appearance.rs
blue = Синий

# src/ui/settings_window/appearance.rs
purple = Фиолетовый

# src/ui/settings_window/appearance.rs
pink = Розовый

# src/ui/settings_window/appearance.rs
red = Красный

# src/ui/settings_window/appearance.rs
orange = Оранжевый

# src/ui/settings_window/appearance.rs
green = Зелёный

# src/ui/settings_window/appearance.rs
teal = Бирюзовый

# src/ui/settings_window/customize.rs
show-edit-button = Кнопка «Изменить» в нижней панели
show-edit-button-description = В режиме редактирования на главной появляются ручки для перетаскивания виджетов. Запускайте его отсюда, чтобы нижняя панель оставалась компактной.
start-editing = Начать

# src/ui/settings_window/customize.rs
use-two-columns = Использовать два столбца

# src/ui/settings_window/customize.rs
several-accounts-of-one-provider = Несколько аккаунтов одного провайдера
follow-t3-code-accounts = Добавлять аккаунты T3 Code автоматически
follow-t3-code-accounts-description = Каждый аккаунт Antigravity, в который вы вошли в T3 Code, получает здесь свой экземпляр с тем же именем, что и в T3 Code.

# src/ui/settings_window/customize.rs
separate-tabs-gives-every-instance-its-own-tab-grouped-shows-one = Отдельные вкладки — по вкладке на каждый экземпляр. Группы — одна вкладка на провайдера с переключателем аккаунтов или всеми аккаунтами друг под другом.

# src/ui/settings_window/customize.rs
use-monochrome-icons = Использовать монохромные значки

# src/ui/settings_window/customize.rs
draw-provider-marks-in-the-popup-without-brand-colors = Показывать значки провайдеров без фирменных цветов.

# src/ui/settings_window/onboarding.rs
show-used-instead-of-remaining = Показывать использованное вместо остатка

# src/ui/settings_window/customize.rs
show-usage-in-values-when-possible = Показывать использование в числах, если доступно

# src/ui/settings_window/customize.rs
adds-exact-used-limit-amounts-next-to-percentages-when-a-provider = Добавляет точные значения использования и лимита рядом с процентами, если провайдер их сообщает.

# src/ui/settings_window/onboarding.rs
show-usage-pace = Показывать темп использования

# src/ui/settings_window/onboarding.rs
marks-whether-you-re-burning-quota-faster-or-slower-than-an-even = Показывает, расходуется ли лимит быстрее или медленнее равномерного темпа.

# src/ui/settings_window/onboarding.rs
show-account-name = Показывать имя аккаунта

# src/ui/settings_window/customize.rs
show-on-home-tab = Показывать на главной

# src/ui/settings_window/customize.rs
layout = Расположение

# src/ui/settings_window/customize.rs
donut = Кольцевая диаграмма

# src/ui/settings_window/customize.rs
cards = Карточки

# src/ui/settings_window/customize.rs
tabs = Вкладки
enable-active-threads = Отслеживать активные треды
active-threads-description = Пока попап открыт, показывать активность провайдеров, включённых в статистику использования.
show-active-threads-tab = Показывать в нижней панели
active-threads-tab-description = Список можно открыть и по клику на индикатор активности рядом с провайдером.
hide-empty-threads-tab = Скрывать вкладку, если нет активных тредов
active-threads-tab-disabled = Сначала включите показ вкладки в нижней панели.
active-threads-disabled = Сначала включите отслеживание тредов.

# src/ui/settings_window/customize.rs
usage-widget = Виджет использования

# src/ui/settings_window/customize.rs
card = Карточка

# src/ui/settings_window/customize.rs
tab = Вкладка

# src/ui/settings_window/customize.rs
popup-cards = Карточки всплывающего окна

# src/ui/settings_window/customize.rs
choose-which-cards-this-account-shows-on-home-and-on-its-own-tab = Выберите карточки аккаунта для главной и его собственной вкладки.

# src/ui/settings_window/customize.rs
choose-which-cards-this-account-shows-on-its-own-tab-turn-on-show = Выберите карточки аккаунта для его вкладки. Включите показ на главной, чтобы выбрать карточки главной.

# src/ui/settings_window/general.rs
msg-30-seconds = 30 секунд

# src/ui/settings_window/general.rs
msg-1-minute = 1 минута

# src/ui/settings_window/general.rs
msg-2-minutes = 2 минуты

# src/ui/settings_window/general.rs
msg-5-minutes = 5 минут

# src/ui/settings_window/general.rs
msg-10-minutes = 10 минут

# src/ui/settings_window/general.rs
msg-15-minutes = 15 минут

# src/ui/settings_window/general.rs
msg-30-minutes = 30 минут

# src/ui/settings_window/general.rs
msg-45-minutes = 45 минут

# src/ui/settings_window/general.rs
msg-60-minutes = 60 минут

# src/ui/settings_window/onboarding.rs
start-with-windows = Запускать вместе с Windows

# src/ui/settings_window/general.rs
open-codex-minibar-in-the-tray-when-you-sign-in = Открывать Codex Minibar в трее при входе в систему.

# src/ui/settings_window/onboarding.rs
refresh-interval = Интервал обновления

# src/ui/settings_window/general.rs
how-often-this-instance-s-quotas-are-read = Как часто считываются лимиты этого экземпляра. Более длинный интервал помогает не упираться в ограничения запросов провайдера.

# src/ui/settings_window/general.rs
enable-usage-stats = Включить статистику использования

# src/ui/settings_window/general.rs
scan-local-provider-history-for-the-usage-tab-and-cost-totals = Сканировать локальную историю провайдеров для вкладки использования и подсчёта стоимости.

# src/ui/settings_window/general.rs
collection-period = Период сбора

# src/ui/settings_window/general.rs
how-often-local-provider-history-is-scanned = Как часто сканируется локальная история провайдеров.

# src/ui/settings_window/general.rs
check-for-confirmed-tibo-resets = Проверять подтверждённые сбросы Tibo

# src/ui/settings_window/general.rs
reads-the-app-s-public-github-feed-and-keeps-the-latest-announcem = Читает публичную ленту приложения на GitHub и сохраняет последнее объявление в кэше.

# src/ui/settings_window/general.rs
notify-when-new-reset-info-arrives = Уведомлять о новых сведениях о сбросе

# src/ui/settings_window/general.rs
shows-a-notification-when-the-feed-reports-a-possible-reset-never = Показывает уведомление, когда в ленте появляется возможный сброс, а не в момент сброса.

# src/ui/settings_window/general.rs
check-every = Проверять каждые

# src/ui/settings_window/general.rs
the-feed-is-also-checked-immediately-when-the-app-starts-or-this = Лента также проверяется сразу при запуске приложения или включении этой настройки.

# src/ui/settings_window/general.rs
msg-1-hour = 1 час

# src/ui/settings_window/general.rs
msg-3-hours = 3 часа

# src/ui/settings_window/general.rs
msg-2-hours = 2 часа

# src/ui/settings_window/general.rs
msg-5-hours = 5 часов

# src/ui/settings_window/general.rs
msg-6-hours = 6 часов

# src/ui/settings_window/general.rs
msg-12-hours = 12 часов

# src/ui/settings_window/general.rs
msg-24-hours = 24 часа

# src/ui/settings_window/general.rs
tibo-resets = Сбросы Tibo™

# src/ui/settings_window/general.rs
enable-a-provider-in-the-providers-tab-to-include-it-here = Включите провайдера на вкладке «Провайдеры», чтобы добавить его сюда.

# src/ui/settings_window/general.rs
add-a-management-key = Добавить ключ управления

# src/ui/settings_window/general.rs
usage-statistics-are-off-on-this-provider-s-page = Статистика использования выключена на странице провайдера

# src/ui/settings_window/general.rs
included-providers = Учитываемые провайдеры

# src/ui/settings_window/general.rs
choose-which-accounts-count-toward-this-machine-s-usage-tab-and-h = Выберите аккаунты для вкладки использования и общего итога на главной на этом компьютере. Исключённые аккаунты продолжают собирать данные и показывают их на своей странице.

# src/ui/settings_window/integrations.rs
download-the-latest-stream-deck-companion-from-github-and-open-it = Скачать последнюю версию дополнения Stream Deck с GitHub и открыть установщик.

# src/ui/settings_window/integrations.rs
downloading-the-latest-stream-deck-companion-from-github = Скачивание последней версии дополнения Stream Deck с GitHub...

# src/ui/settings_window/integrations.rs
opening-the-stream-deck-installer = Открытие установщика Stream Deck...

# src/ui/settings_window/integrations.rs
the-installer-is-open-finish-the-installation-in-stream-deck = Установщик открыт. Завершите установку в Stream Deck.

# src/ui/settings_window/integrations.rs
the-plugin-could-not-be-downloaded-or-opened-try-again = Не удалось скачать или открыть плагин. Повторите попытку.

# src/ui/settings_window/integrations.rs
downloading = Скачивание...

# src/ui/settings_window/integrations.rs
opening = Открытие...

# src/ui/settings_window/integrations.rs
install-plugin = Установить плагин

# src/ui/settings_window/integrations.rs
stream-deck-companion = Дополнение Stream Deck

# src/ui/settings_window/integrations.rs
check-your-connection-then-try-again = Проверьте подключение и повторите попытку.

# src/ui/settings_window/providers/page.rs
on = Вкл.

# src/ui/settings_window/providers/page.rs
off = Выкл.

# src/ui/gui/kit.rs
more-options = Другие действия

# src/ui/gui/kit.rs
custom-color = Свой цвет

# src/ui/settings_window/troubleshoot.rs
run-troubleshoot-with-ai = Диагностика с ИИ

# src/ui/settings_window/log.rs
let-an-installed-ai-cli-read-the-log-and-investigate-a-problem = Разрешить установленному ИИ-инструменту прочитать журнал и разобраться в проблеме.

# src/ui/settings_window/log.rs
choose-tool = Выбрать инструмент

# src/ui/settings_window/log.rs
application-log = Журнал приложения

# src/ui/settings_window/log.rs
log-txt-in-the-app-data-folder = log.txt в папке данных приложения.

# src/ui/settings_window/log.rs
open-log-txt = Открыть log.txt

# src/ui/settings_window/log.rs
could-not-open-log-txt = Не удалось открыть log.txt

# src/ui/settings_window/log.rs
open-logs-folder = Открыть папку журналов

# src/ui/settings_window/log.rs
could-not-open-logs-folder = Не удалось открыть папку журналов

# src/ui/settings_window/log.rs
no-log-events-yet = В журнале пока нет событий.

# src/ui/settings_window/log.rs
live-tail = В реальном времени

# src/ui/settings_window/log.rs
no-supported-ai-tool-found = Поддерживаемый ИИ-инструмент не найден

# src/ui/settings_window/log.rs
install-codex-or-claude-code-and-make-it-available-to-minibar = Установите Codex или Claude Code и сделайте его доступным для Minibar.

# src/ui/settings_window/window.rs
general = Общие

# src/ui/settings_window/window.rs
appearance = Оформление

# src/ui/settings_window/window.rs
providers = Провайдеры

# src/ui/settings_window/window.rs
customize = Вид окна

# src/ui/settings_window/window.rs
limit-activation = Активация лимитов

# src/ui/settings_window/window.rs
tray = Трей

# src/ui/settings_window/window.rs
notifications = Уведомления

# src/ui/settings_window/window.rs
advanced = Дополнительно

# src/ui/settings_window/window.rs
log = Журнал

# src/ui/settings_window/window.rs
integrations = Интеграции

# src/ui/settings_window/nav.rs
about-updates = О приложении и обновления

# src/ui/settings_window/onboarding.rs
successful-activations = Успешные активации

# src/ui/settings_window/onboarding.rs
failed-activations = Неудачные активации

# src/ui/settings_window/onboarding.rs
when-limits-reset = При сбросе лимитов

# src/ui/settings_window/onboarding.rs
when-5-hour-remaining-hits = Когда остаток 5-часового лимита достигает { $v0 }%

# src/ui/settings_window/onboarding.rs
when-weekly-remaining-hits = Когда остаток недельного лимита достигает { $v0 }%

# src/ui/settings_window/onboarding.rs
low-usage = Низкий остаток

# src/ui/settings_window/notifications.rs
shows-a-notification-once-per-window-when-the-remaining-share-dro = Уведомляет один раз за период лимита, когда остаток опускается до порога.

# src/ui/settings_window/notifications.rs
threshold = Порог

# src/ui/settings_window/onboarding.rs
found-in-opencode-auth-or-local-history = Найден в авторизации OpenCode или локальной истории.

# src/ui/settings_window/onboarding.rs
not-found-turn-it-on-if-it-s-set-up-elsewhere = Не найден. Включите, если он настроен в другом месте.

# src/ui/settings_window/onboarding.rs
account-credentials-are-already-set = Данные авторизации аккаунта уже заданы.

# src/ui/settings_window/onboarding.rs
optional-add-accounts-later-in-providers = Необязательно. Аккаунты можно добавить позже в разделе «Провайдеры».

# src/ui/settings_window/onboarding.rs
found-an-official-agy-sign-in-on-this-pc = На этом компьютере найдена официальная авторизация agy.

# src/ui/settings_window/onboarding.rs
not-found-sign-in-with-agy-before-enabling-it = Не найдена. Войдите через agy перед включением.

# src/ui/settings_window/onboarding.rs
found-an-official-grok-cli-sign-in-on-this-pc = На этом компьютере найдена официальная авторизация Grok CLI.

# src/ui/settings_window/onboarding.rs
not-found-run-grok-login-before-enabling-it = Не найдена. Выполните grok login перед включением.

# src/ui/settings_window/onboarding.rs
found-an-official-command-code-cli-sign-in-on-this-pc = На этом компьютере найдена официальная авторизация Command Code CLI.

# src/ui/settings_window/onboarding.rs
not-found-run-cmdc-login-before-enabling-it = Не найдена. Выполните cmdc login перед включением.

# src/ui/settings_window/onboarding.rs
found-kiro-ide-kiro-crew-or-a-signed-in-kiro-cli = Найдены Kiro IDE, Kiro Crew или авторизованный Kiro CLI.

# src/ui/settings_window/onboarding.rs
not-found-install-kiro-ide-or-kiro-crew-or-sign-in-to-kiro-cli = Не найдены. Установите Kiro IDE или Kiro Crew либо войдите в Kiro CLI.

# src/ui/settings_window/onboarding.rs
found-on-this-pc = Найден на этом компьютере.

# src/ui/settings_window/onboarding.rs
not-found-turn-it-on-if-it-s-installed-somewhere-else = Не найден. Включите, если он установлен в другом месте.

# src/ui/settings_window/onboarding.rs
setup-could-not-be-saved = Не удалось сохранить настройку

# src/ui/settings_window/onboarding.rs
detected = Обнаружен

# src/ui/settings_window/onboarding.rs
starts-a-new-codex-or-claude-session-as-soon-as-a-window-is-avail = Начинает новую сессию Codex, Claude или Antigravity (Gemini), как только доступен лимит, не дожидаясь первого запроса.

# src/ui/settings_window/onboarding.rs
collect-usage-data = Собирать данные использования

# src/ui/settings_window/onboarding.rs
scans-local-provider-history-for-usage-stats = Сканирует локальную историю провайдеров для статистики использования.

# src/ui/settings_window/onboarding.rs
startup = Запуск

# src/ui/settings_window/providers/page.rs
features = Возможности

# src/ui/settings_window/onboarding.rs
customization = Настройка вида

# src/ui/settings_window/onboarding.rs
when-a-new-version-is-found = При обнаружении новой версии

# src/ui/settings_window/onboarding.rs
activity = Активность

# src/ui/settings_window/onboarding.rs
choose-providers = Выберите провайдеров
choose-a-theme = Выберите тему
theme-step-description = Выберите цвета для настроек и всплывающего окна. Всплывающее окно сразу показывает каждый выбор.

# src/ui/settings_window/onboarding.rs
we-turned-on-the-providers-found-on-this-pc-you-can-change-this-l = Мы включили провайдеров, найденных на этом компьютере. Это можно изменить позже.

# src/ui/settings_window/onboarding.rs
general-settings = Общие настройки

# src/ui/settings_window/onboarding.rs
you-can-change-these-later-in-settings = Их можно изменить позже в настройках.

# src/ui/settings_window/onboarding.rs
turn-off-anything-you-don-t-want-to-hear-about-you-can-change-the = Выключите ненужные уведомления. Это можно изменить позже в настройках.

# src/ui/settings_window/window.rs
back = Назад

# src/ui/settings_window/onboarding.rs
continue = Продолжить

# src/ui/settings_window/tray.rs
done = Готово

# src/ui/settings_window/providers/dialog.rs
details = Подробности

# src/ui/settings_window/providers/dialog.rs
added = Добавлен

# src/ui/settings_window/providers/dialog.rs
reads-the-session-and-weekly-limits-of-a-claude-subscription-with = Читает сессионный и недельный лимиты подписки Claude без авторизации Claude Code.

# src/ui/settings_window/providers/dialog.rs
msg-1-open-claude-in-a-separate-browser-profile-or-private-window-sig = 1. Откройте Claude в отдельном профиле браузера или приватном окне. Войдите в нужный аккаунт и проверьте его адрес почты в настройках Claude.

# src/ui/settings_window/providers/dialog.rs
open-claude-ai = Открыть claude.ai

# src/ui/settings_window/providers/dialog.rs
msg-2-in-chrome-or-edge-press-f12-open-application-storage-cookies-an = 2. В Chrome или Edge нажмите F12. Откройте Application > Storage > Cookies и выберите https://claude.ai.

# src/ui/settings_window/providers/dialog.rs
msg-3-find-sessionkey-copy-its-value-not-its-name-or-the-whole-cookie = 3. Найдите sessionKey. Скопируйте его значение Value, а не имя или всю таблицу cookie, и вставьте в поле выше.

# src/ui/settings_window/providers/dialog.rs
how-to-view-cookies-in-chrome = Как посмотреть cookie в Chrome

# src/ui/settings_window/providers/dialog.rs
a-cookie-header-containing-sessionkey-also-works-when-the-session = Подойдёт и заголовок Cookie с sessionKey. Когда сессия истечёт, вставьте новый.

# src/ui/settings_window/providers/dialog.rs
use-the-access-token-from-a-claude-code-subscription-login-miniba = Используйте токен доступа авторизации подписки Claude Code. Minibar не может обновлять вставленный токен; по возможности выбирайте источник «Папка конфигурации».

# src/ui/settings_window/providers/dialog.rs
copy-only-claudeaioauth-accesstoken-starts-with-sk-ant-oat-from-t = Скопируйте только claudeAiOauth.accessToken (начинается с sk-ant-oat) из файла .credentials.json этой авторизации, без кавычек. Не используйте claude setup-token: у него может не быть доступа к использованию.

# src/ui/settings_window/providers/dialog.rs
claude-code-log-in-with-multiple-accounts = Claude Code: вход в несколько аккаунтов

# src/ui/settings_window/providers/dialog.rs
requires-a-claude-subscription-login-with-usage-access-api-keys-a = Нужна авторизация подписки Claude с доступом к использованию. API-ключи и ключи Admin API не показывают лимиты подписки.

# src/ui/settings_window/providers/dialog.rs
this-provider = этот провайдер

# src/ui/settings_window/providers/dialog.rs
track-another-account-or-a-provider-minibar-has-not-shown-yet = Отслеживайте ещё один аккаунт или провайдера, которого Minibar пока не показывал.

# src/ui/settings_window/providers/dialog.rs
e-g-work = например, Рабочий

# src/ui/settings_window/providers/page.rs
name = Название

# src/ui/settings_window/providers/dialog.rs
shown-on-its-tab-home-card-tray-and-notifications = Показывается на вкладке, карточке главной, в трее и уведомлениях.

# src/ui/settings_window/providers/page.rs
badge = Метка

# src/ui/settings_window/providers/dialog.rs
auto = Авто

# src/ui/settings_window/providers/page.rs
badge-color = Цвет метки

# src/ui/settings_window/providers/dialog.rs
up-to-three-letters-empty-uses-the-name-s-initials-badges-show-wh = До трёх букв; пустое поле использует инициалы названия. Метки видны, когда включено несколько экземпляров провайдера.

# src/ui/settings_window/window.rs
add-provider = Добавить провайдера

# src/ui/settings_window/providers/dialog.rs
next = Далее

# src/ui/settings_window/providers/dialog.rs
minibar-stops-reading-name-and-forgets-its-saved-keys-schedules-t = Minibar перестанет читать { $name } и забудет сохранённые ключи, расписания, индикаторы трея и положение на главной.{ $v0 }

# src/ui/settings_window/providers/dialog.rs
its-config-folder-stays-on-disk = { " " }Папка конфигурации останется на диске.

# src/ui/settings_window/providers/dialog.rs
delete-name = Удалить { $name }?

# src/ui/settings_window/providers/dialog.rs
delete = Удалить

# src/ui/settings_window/providers/dialog.rs
finish-signing-in-in-your-browser-cancel-stops-this-login = Завершите вход в браузере. Отмена остановит этот вход.

# src/ui/settings_window/providers/dialog.rs
runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = Запускает собственный вход Claude Code для { $name }, передавая папку конфигурации как CLAUDE_CONFIG_DIR. Авторизация остаётся в этой папке, и Claude Code обновляет её. Нужна нативная версия Claude Code для Windows.

# src/ui/settings_window/providers/dialog.rs
runs-codex-s-own-login-for-name-with-its-config-folder-as-codex-h = Запускает собственный вход Codex для { $name }, передавая папку конфигурации как CODEX_HOME. Авторизация остаётся в этой папке, и Codex обновляет её. Нужен нативный Codex CLI или настольное приложение.

# src/ui/settings_window/providers/dialog.rs
sign-in-to-name = Войти в { $name }

# src/ui/settings_window/providers/page.rs
sign-in = Войти

# src/ui/settings_window/providers/dialog.rs
for = Для { $v0 }.

# src/ui/settings_window/providers/dialog.rs
browser-session = Сессия браузера

# src/ui/settings_window/providers/dialog.rs
oauth-token = Токен OAuth

# src/ui/settings_window/providers/dialog.rs
session-key = Ключ сессии

# src/ui/settings_window/providers/dialog.rs
paste-the-sessionkey-value = Вставьте значение sessionKey

# src/ui/settings_window/providers/dialog.rs
oauth-access-token = Токен доступа OAuth

# src/ui/settings_window/providers/dialog.rs
the-saved-credential-is-replaced-only-after-the-new-one-passes-th = Сохранённые данные заменяются только после успешной проверки новых.

# src/ui/settings_window/providers/dialog.rs
claude-credential = Данные авторизации Claude

# src/ui/settings_window/providers/dialog.rs
check-and-save = Проверить и сохранить

# src/ui/settings_window/providers/dialog.rs
key-name-optional = Название ключа (необязательно)

# src/ui/settings_window/providers/dialog.rs
e-g-personal = например, Личный

# src/ui/settings_window/providers/dialog.rs
leave-blank-to-use-the-name-from-openrouter = Оставьте пустым, чтобы использовать название из OpenRouter.

# src/ui/settings_window/providers/dialog.rs
minibar-checks-the-key-with-openrouter-before-saving-it = Minibar проверяет ключ в OpenRouter перед сохранением.

# src/ui/settings_window/providers/dialog.rs
replace-api-key = Заменить API-ключ

# src/ui/settings_window/providers/page.rs
add-api-key = Добавить API-ключ

# src/ui/settings_window/providers/page.rs
management-key = Ключ управления

# src/ui/settings_window/providers/dialog.rs
create-one-under-settings-management-keys-on-openrouter-ai = Создайте его в разделе Settings → Management keys на openrouter.ai.

# src/ui/settings_window/providers/dialog.rs
replace-management-key = Заменить ключ управления

# src/ui/settings_window/providers/page.rs
add-management-key = Добавить ключ управления

# src/ui/settings_window/providers/dialog.rs
key-name = Название ключа

# src/ui/settings_window/providers/page.rs
rename-key = Переименовать ключ

# src/ui/settings_window/providers/dialog.rs
save = Сохранить

# src/ui/settings_window/providers/dialog.rs
this-key = этот ключ

# src/ui/settings_window/providers/dialog.rs
minibar-stops-tracking-hint-the-key-keeps-working-on-openrouter = Minibar перестанет отслеживать { $hint }. Ключ продолжит работать в OpenRouter.

# src/ui/settings_window/providers/dialog.rs
remove-api-key = Удалить API-ключ?

# src/ui/settings_window/tray.rs
remove = Удалить

# src/ui/settings_window/providers/dialog.rs
minibar-stops-showing-credit-balance-and-usage-history-for-the-ke = Minibar перестанет показывать кредитный баланс и историю использования для { $v0 }. Ключ продолжит работать в OpenRouter.

# src/ui/settings_window/providers/dialog.rs
remove-management-key = Удалить ключ управления?

# src/ui/settings_window/providers/dialog.rs
saved-in-windows-user-storage-never-in-the-settings-file = Сохраняется в хранилище пользователя Windows, а не в файле настроек.

# src/ui/settings_window/providers/dialog.rs
save-key = Сохранить ключ

# src/ui/settings_window/providers/dialog.rs
minibar-forgets-the-saved-key-of-it-keeps-working-with-opencode = Minibar забудет сохранённый ключ для { $v0 }. Ключ продолжит работать в OpenCode.

# src/ui/settings_window/providers/dialog.rs
signing-in = Вход…

# src/ui/settings_window/providers/page.rs
checking = Проверка…

# src/ui/settings_window/providers/dialog.rs
choose-a-provider = Выберите провайдера.

# src/ui/settings_window/providers/dialog.rs
reason-it-is-already-in-the-list = { $reason }. Он уже есть в списке.

# src/ui/settings_window/providers/dialog.rs
added-name = Добавлен { $name }.

# src/ui/settings_window/providers/dialog.rs
could-not-add-the-provider-error = Не удалось добавить провайдера: { $error }

# src/ui/settings_window/providers.rs
this-provider-no-longer-exists = Этот провайдер больше не существует.

# src/ui/settings_window/providers/dialog.rs
could-not-delete-the-provider-error = Не удалось удалить провайдера: { $error }

# src/ui/settings_window/providers/dialog.rs
paste-a-credential-first = Сначала вставьте данные авторизации.

# src/ui/settings_window/providers/dialog.rs
credential-saved-in-windows-user-storage = Данные авторизации сохранены в хранилище пользователя Windows.

# src/ui/settings_window/providers/dialog.rs
paste-a-key-first = Сначала вставьте ключ.

# src/ui/settings_window/providers/dialog.rs
this-account-no-longer-exists = Этот аккаунт больше не существует.

# src/ui/settings_window/providers/dialog.rs
api-key-saved-in-windows-user-storage = API-ключ сохранён в хранилище пользователя Windows.

# src/ui/settings_window/providers/dialog.rs
management-key-replaced = Ключ управления заменён.

# src/ui/settings_window/providers/dialog.rs
management-key-added = Ключ управления добавлен.

# src/ui/settings_window/providers/dialog.rs
could-not-rename-the-key-error = Не удалось переименовать ключ: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-renamed = API-ключ переименован.

# src/ui/settings_window/providers/dialog.rs
could-not-remove-the-key-error = Не удалось удалить ключ: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-removed = API-ключ удалён.

# src/ui/settings_window/providers/dialog.rs
management-key-removed = Ключ управления удалён.

# src/ui/settings_window/providers/dialog.rs
could-not-save-the-key-error = Не удалось сохранить ключ: { $error }

# src/ui/settings_window/providers/dialog.rs
api-key-saved = API-ключ сохранён.

# src/ui/settings_window/providers/dialog.rs
switch-source-to-config-folder-to-sign-in = Для входа выберите источник «Папка конфигурации».

# src/ui/settings_window/providers/dialog.rs
this-provider-has-no-config-folder = У этого провайдера нет папки конфигурации.

# src/ui/settings_window/providers/dialog.rs
another-instance-already-reads-this-config-folder-choose-a-differ = Другой экземпляр уже читает эту папку конфигурации. Сначала выберите другую папку.

# src/ui/settings_window/providers/dialog.rs
this-provider-has-no-sign-in = У этого провайдера нет входа.

# src/ui/settings_window/providers/dialog.rs
signed-in-its-cli-keeps-the-login-fresh-in-its-config-folder = Вход в { $v0 } выполнен. Его CLI обновляет авторизацию в своей папке конфигурации.

# src/ui/settings_window/providers/page.rs
no-keys-yet = Ключей пока нет

# src/ui/settings_window/providers/page.rs
management-key-5c8cf2 = { " " }· ключ управления

# src/ui/settings_window/providers/page.rs
using-a-saved-credential = Используются сохранённые данные авторизации

# src/ui/settings_window/providers/page.rs
paste-a-credential-under-account = Вставьте данные авторизации в разделе «Аккаунт»

# src/ui/settings_window/providers/page.rs
needs-an-api-key-or-opencode-sign-in = Нужен API-ключ или вход в OpenCode

# src/ui/settings_window/providers/page.rs
needs-an-api-key = Нужен API-ключ

# src/ui/settings_window/providers/page.rs
not-found-set-its-folder-under-runtime = Не найден. Укажите папку в разделе «Установка».

# src/ui/settings_window/providers/page.rs
using-a-saved-api-key = Используется сохранённый API-ключ

# src/ui/settings_window/providers/page.rs
using-opencode-sign-in-or-local-history = Используется вход OpenCode или локальная история

# src/ui/settings_window/providers/page.rs
reading-cli = Чтение { $cli }

# src/ui/settings_window/providers/page.rs
reading-crew = Чтение { $crew }

# src/ui/settings_window/providers/page.rs
reading-app = Чтение { $app }

# src/ui/settings_window/providers/page.rs
checking-kiro-ide-kiro-crew-and-cli = Проверка Kiro IDE, Kiro Crew и CLI…

# src/ui/settings_window/providers/page.rs
checking-installed-app-and-cli = Проверка установленного приложения и CLI…

# src/ui/settings_window/providers/page.rs
checking-cli = Проверка CLI…

# src/ui/settings_window/providers/page.rs
checking-installed-app = Проверка установленного приложения…

# src/ui/settings_window/providers/page.rs
no-providers-yet-add-one-to-start-reading-limits = Провайдеров пока нет. Добавьте провайдера, чтобы читать лимиты.

# src/ui/settings_window/providers/page.rs
is-off-so-it-doesn-t-appear-in-the-minibar-or-tray-turn-it-on-to = { $v0 } выключен и не отображается в Minibar или трее. Включите его, чтобы читать использование.

# src/ui/settings_window/providers/page.rs
replace-chatgpt-logo-with-codex = Заменить логотип ChatGPT на Codex
use-cursor-name = Показывать Cursor вместо Grok Build
show-fable-inside-the-weekly-bar = Показывать Fable в недельной полосе
draws-the-fable-only-limit-as-a-colored-segment-of-the-weekly-bar = Показывает лимит только для Fable цветным сегментом недельной полосы вместо отдельной карточки.

# src/ui/settings_window/providers/page.rs
limits-only = Только лимиты

# src/ui/settings_window/providers/page.rs
delete-provider = Удалить провайдера

# src/ui/settings_window/providers/page.rs
display-name = Отображаемое название

# src/ui/settings_window/providers/page.rs
shown-on-popup-tabs-home-cards-the-tray-and-notifications = Показывается на вкладках окна, карточках главной, в трее и уведомлениях.

# src/ui/settings_window/providers/page.rs
up-to-three-letters-leave-empty-to-use-the-name-s-initials-shown = До трёх букв. Оставьте пустым для инициалов названия. Показывается, когда включено несколько экземпляров провайдера.

# src/ui/settings_window/providers/page.rs
auto-uses-a-neutral-plate-that-follows-the-theme = Авто использует нейтральный фон в цвет темы.

# src/ui/settings_window/providers/page.rs
show-on-home = Показывать на главной

# src/ui/settings_window/providers/page.rs
its-provider-tab-stays-available-when-hidden-from-home = Вкладка провайдера доступна, даже если он скрыт с главной.

# src/ui/settings_window/providers/page.rs
credential = Авторизация

# src/ui/settings_window/providers/page.rs
signed-in-as-identity = Вы вошли как { $identity }

# src/ui/settings_window/providers/page.rs
saved-in-windows-user-storage = Сохранено в хранилище пользователя Windows

# src/ui/settings_window/providers/page.rs
paste-a-sessionkey-or-an-oauth-access-token = Вставьте sessionKey или токен доступа OAuth.

# src/ui/settings_window/providers/page.rs
reads-limits-only-minibar-cannot-refresh-a-pasted-credential = Читает только лимиты. Minibar не может обновлять вставленные данные авторизации.

# src/ui/settings_window/providers/page.rs
replace-credential = Заменить авторизацию

# src/ui/settings_window/providers/page.rs
add-credential = Добавить авторизацию

# src/ui/settings_window/providers/page.rs
signed-in-account = Авторизованный аккаунт

# src/ui/settings_window/providers/page.rs
not-signed-in-yet-or-no-limits-read-so-far = Вход ещё не выполнен или лимиты ещё не считаны.

# src/ui/settings_window/providers/page.rs
account = Аккаунт

# src/ui/settings_window/providers/page.rs
runtime = Установка

# src/ui/settings_window/providers/page.rs
minibar-finds-these-automatically = { $v0 } Minibar находит их автоматически.

# src/ui/settings_window/providers/page.rs
in-use = Используется

# src/ui/settings_window/providers/page.rs
found = Найден

# src/ui/settings_window/providers/page.rs
copy-path = Копировать путь

# src/ui/settings_window/providers/page.rs
open-folder = Открыть папку

# src/ui/settings_window/providers/page.rs
path-copied = Путь скопирован.

# src/ui/settings_window/providers/page.rs
not-installed-or-installed-somewhere-minibar-doesn-t-look = Не установлен или установлен в месте, где Minibar не ищет.

# src/ui/settings_window/providers/page.rs
not-found = Не найден

# src/ui/settings_window/providers/page.rs
choose-folder = Выбрать папку…

# src/ui/settings_window/providers/page.rs
select-folder = Выбрать папку

# src/ui/settings_window/providers/page.rs
choose-folder-1838a4 = Выберите папку

# src/ui/settings_window/providers/page.rs
only-needed-if-automatic-detection-misses-your-install = Нужно только если автоматическое обнаружение не нашло установку.

# src/ui/settings_window/providers/page.rs
source = Источник

# src/ui/settings_window/providers/page.rs
config-folder-reads-the-claude-code-login-in-claude-config-dir-ma = Папка конфигурации читает авторизацию Claude Code из CLAUDE_CONFIG_DIR. Ручная авторизация читает только лимиты из вставленных данных.

# src/ui/settings_window/providers/page.rs
config-folder = Папка конфигурации

# src/ui/settings_window/providers/page.rs
manual = Вручную

# src/ui/settings_window/providers/page.rs
passed-to-the-cli-as-env-leave-empty-to-use = Передаётся в CLI как { $env }. Оставьте пустым, чтобы использовать { $v0 }.

# src/ui/settings_window/providers/page.rs
the-standard-folder = стандартную папку

# src/ui/settings_window/providers/page.rs
a-folder-minibar-creates-for-this-instance = папку, которую Minibar создаёт для этого экземпляра

# src/ui/settings_window/providers/page.rs
other-already-reads-this-folder-two-instances-must-not-share-a-lo = { $other } уже читает эту папку. Два экземпляра не должны использовать одну авторизацию, иначе использование считается дважды.

# src/ui/settings_window/providers/page.rs
automatic-activation = Автоматическая активация

# src/ui/settings_window/providers/page.rs
starts-this-account-s-5-hour-window-when-it-resets-using-its-own = Начинает 5-часовой период аккаунта после сброса, используя его авторизацию. Расписания и паузы — в разделе «Активация лимитов».

# src/ui/settings_window/providers/page.rs
usage-statistics = Статистика использования

# src/ui/settings_window/providers/page.rs
scans-this-instance-s-local-history-for-its-usage-card-turn-off-t = Сканирует локальную историю экземпляра для его карточки использования. Выключите, чтобы полностью остановить сбор.

# src/ui/settings_window/providers/page.rs
opencode-sign-in-or-local-history = Вход OpenCode или локальная история

# src/ui/settings_window/providers/page.rs
found-in-opencode-auth-environment-a-saved-key-or-local-history = Найдено в авторизации OpenCode, переменных окружения, сохранённом ключе или локальной истории.

# src/ui/settings_window/providers/page.rs
nothing-found-in-opencode-auth-environment-or-local-history = Ничего не найдено в авторизации OpenCode, переменных окружения или локальной истории.

# src/ui/settings_window/providers/page.rs
replace-key = Заменить ключ

# src/ui/settings_window/providers/page.rs
optional-only-needed-without-opencode-sign-in-on-this-pc = Необязательно. Нужно только без входа OpenCode на этом компьютере.

# src/ui/settings_window/providers/page.rs
add-the-key-of-the-account-this-instance-tracks = Добавьте ключ аккаунта, который отслеживает этот экземпляр.

# src/ui/settings_window/providers/page.rs
keys = Ключи

# src/ui/settings_window/providers/page.rs
a-management-key-shows-credit-balance-and-usage-history-api-keys = Ключ управления показывает кредитный баланс и историю использования. API-ключи показывают расходы по каждому ключу.

# src/ui/settings_window/providers/page.rs
could-not-read-the-saved-key-reopen-this-page-to-retry = Не удалось прочитать сохранённый ключ. Откройте страницу снова, чтобы повторить попытку.

# src/ui/settings_window/providers/page.rs
credit-balance-and-account-wide-usage-history = Кредитный баланс и история использования всего аккаунта

# src/ui/settings_window/providers/page.rs
not-added-add-one-to-see-credit-balance-and-usage-history = Не добавлен. Добавьте, чтобы видеть кредитный баланс и историю использования.

# src/ui/settings_window/providers/page.rs
last-updated = Последнее обновление: { $v0 }, { $v1 }

# src/ui/settings_window/providers/page.rs
no-api-keys-yet-add-one-to-track-spend-per-key = API-ключей пока нет. Добавьте ключ, чтобы отслеживать его расходы.

# src/ui/settings_window/providers/page.rs
key = Ключ

# src/ui/settings_window/providers/page.rs
spend = Расходы

# src/ui/settings_window/providers/page.rs
limit = Лимит

# src/ui/settings_window/providers/page.rs
error-reopen-this-page-to-retry = { $error }. Откройте страницу снова, чтобы повторить попытку.

# src/ui/settings_window/providers/page.rs
could-not-read-key = Не удалось прочитать ключ

# src/ui/settings_window/providers/page.rs
not-saved = Не сохранён

# src/ui/settings_window/providers/page.rs
unnamed = Без названия

# src/ui/settings_window/providers/page.rs
of-the-limit = { $v0 } из лимита { $v1 }

# src/ui/settings_window/providers/page.rs
no-spend-limit-key-spend-account-credits-purchased = Без лимита расходов. Расходы ключа: { $v0 }. Куплено кредитов аккаунта: { $v1 }.

# src/ui/settings_window/providers/page.rs
none = Нет

# src/ui/settings_window/providers/page.rs
add-key = Добавить ключ

# src/ui/settings_window/providers.rs
openrouter-account-credentials-are-configured = Данные авторизации аккаунта OpenRouter настроены

# src/ui/settings_window/providers.rs
saved-api-key = Сохранённый API-ключ

# src/ui/settings_window/providers.rs
saved-credential = Сохранённые данные авторизации

# src/ui/settings_window/providers.rs
opencode-auth-json-or-local-database = OpenCode auth.json или локальная база данных

# src/ui/settings_window/providers.rs
that-doesn-t-look-like-an-openrouter-key-keys-start-with-sk-or = Это не похоже на ключ OpenRouter. Ключи начинаются с sk-or-.

# src/ui/settings_window/providers.rs
codex-cli-folder = Папка Codex CLI

# src/ui/settings_window/providers.rs
claude-code-cli-folder = Папка Claude Code CLI

# src/ui/settings_window/providers.rs
cursor-app-folder = Папка приложения Cursor
grok-build-app-folder = Папка приложения Grok Build

# src/ui/settings_window/providers.rs
grok-cli-folder = Папка Grok CLI

# src/ui/settings_window/providers.rs
command-code-cli-folder = Папка Command Code CLI

# src/ui/settings_window/providers.rs
kiro-ide-folder = Папка Kiro IDE

# src/ui/settings_window/providers.rs
kiro-crew-app-path = Путь к приложению Kiro Crew

# src/ui/settings_window/providers.rs
kiro-cli-folder = Папка Kiro CLI

# src/ui/settings_window/providers.rs
reads-the-signed-in-codex-cli-or-desktop-app = Читает авторизованный Codex CLI или настольное приложение.

# src/ui/settings_window/providers.rs
reads-your-existing-claude-code-login = Читает существующую авторизацию Claude Code.

# src/ui/settings_window/providers.rs
reads-the-signed-in-cursor-app-for-this-billing-cycle = Читает авторизованное приложение Cursor за текущий расчётный период.
grok-build-billing-description = Читает авторизованное приложение Grok Build за текущий расчётный период.

# src/ui/settings_window/providers.rs
reads-zen-auth-and-local-opencode-history = Читает авторизацию Zen и локальную историю OpenCode.

# src/ui/settings_window/providers.rs
reads-go-quota-windows-and-local-opencode-history = Читает периоды лимитов Go и локальную историю OpenCode.

# src/ui/settings_window/providers.rs
reads-api-key-usage-and-spend-limits-a-management-key-also-enable = Читает использование API-ключей и лимиты расходов. Ключ управления также включает историю использования и кредитный баланс.

# src/ui/settings_window/providers.rs
reads-subscription-quota-from-your-existing-official-agy-windows = Читает лимиты подписки из существующей официальной авторизации agy для Windows.

# src/ui/settings_window/providers.rs
reads-supergrok-subscription-credits-from-your-existing-official = Читает кредиты подписки SuperGrok из существующей официальной авторизации Grok CLI.

# src/ui/settings_window/providers.rs
reads-command-code-5h-weekly-and-monthly-credits-from-your-existin = Читает 5-часовые, недельные и месячные кредиты Command Code из существующей официальной авторизации CLI.

# src/ui/settings_window/providers.rs
fetches-kiro-s-live-monthly-credits-with-its-shared-sign-in-recog = Получает актуальные месячные кредиты Kiro через общую авторизацию; распознаёт установки IDE, Crew и CLI.

# src/ui/settings_window/providers.rs
codex-desktop-app = Настольное приложение Codex

# src/ui/settings_window/providers.rs
codex-cli = Codex CLI

# src/ui/settings_window/providers.rs
claude-desktop-app = Настольное приложение Claude

# src/ui/settings_window/providers.rs
claude-code-cli = Claude Code CLI

# src/ui/settings_window/providers.rs
cursor-app = Приложение Cursor
grok-build-app = Приложение Grok Build

# src/ui/settings_window/providers.rs
antigravity-app = Приложение Antigravity
antigravity-profile-folder = Папка профиля Antigravity
antigravity-default-profile = Оставьте поле пустым для основного аккаунта agy или укажите GEMINI_HOME профиля, в котором уже выполнен вход.
antigravity-isolated-profile = Выберите профиль T3 Code с выполненным входом или укажите эту папку в GEMINI_HOME и выполните agy acp --login в режиме SSH.
antigravity-renewal-failed = Сеанс профиля Antigravity истёк, и agy не смог его продлить; откройте этот аккаунт в T3 Code или запустите agy acp с этим профилем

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
supports-one-instance = { $v0 } поддерживает один экземпляр

# src/ui/settings_window/tray.rs
numbers = Числа

# src/ui/settings_window/tray.rs
progress-bars = Полосы прогресса

# src/ui/settings_window/tray.rs
rings = Кольца

# src/ui/settings_window/tray.rs
reset-time = Время сброса

# src/ui/settings_window/tray.rs
countdown = Обратный отсчёт

# src/ui/settings_window/tray.rs
status = Статус

# src/ui/settings_window/tray.rs
fixed = Фиксированный

# src/ui/settings_window/tray.rs
app-accent = Акцент приложения

# src/ui/settings_window/tray.rs
percentages-as-digits = Проценты цифрами

# src/ui/settings_window/tray.rs
one-bar-per-indicator = По полосе на индикатор

# src/ui/settings_window/tray.rs
nested-rings-one-per-indicator = Вложенные кольца, по одному на индикатор

# src/ui/settings_window/tray.rs
when-the-limit-resets = Когда сбрасывается лимит

# src/ui/settings_window/tray.rs
time-left-until-the-reset = Время до сброса

# src/ui/settings_window/tray.rs
used = Использовано

# src/ui/settings_window/tray.rs
remaining = Осталось

# src/ui/settings_window/tray.rs
app-icon = Значок приложения

# src/ui/settings_window/tray.rs
widget = Виджет { $v0 }

# src/ui/settings_window/tray.rs
the-codex-minibar-icon = Значок Codex Minibar

# src/ui/settings_window/tray.rs
style-no-indicators = { $style } · Нет индикаторов

# src/ui/settings_window/tray.rs
widget-removed = Виджет удалён

# src/ui/settings_window/tray.rs
undo = Отменить

# src/ui/settings_window/tray.rs
tray-icon = Значок трея

# src/ui/settings_window/tray.rs
shows-the-app-icon = Показывает значок приложения.

# src/ui/settings_window/tray.rs
add-widget = Добавить виджет

# src/ui/settings_window/tray.rs
add-app-icon = Добавить значок приложения

# src/ui/settings_window/tray.rs
move-up = Переместить вверх

# src/ui/settings_window/tray.rs
move-down = Переместить вниз

# src/ui/settings_window/tray.rs
edit = Изменить

# src/ui/settings_window/tray.rs
duplicate = Дублировать

# src/ui/settings_window/tray.rs
shows-the-codex-minibar-icon-in-the-notification-area-it-has-no-i = Показывает значок Codex Minibar в области уведомлений. Настраиваемых индикаторов нет.

# src/ui/settings_window/tray.rs
style = Стиль

# src/ui/settings_window/tray.rs
up-to-max-indicators-quotas-drawn-in-this-order-expand-one-to-cha = До { $max_indicators } лимитов в этом порядке. Разверните индикатор, чтобы изменить его.

# src/ui/settings_window/tray.rs
indicators = Индикаторы

# src/ui/settings_window/tray.rs
remove-widget = Удалить виджет

# src/ui/settings_window/tray.rs
add-indicator = Добавить индикатор

# src/ui/settings_window/tray.rs
unsupported = Не поддерживается: { $v0 }

# src/ui/settings_window/tray.rs
remove-indicator = Удалить индикатор

# src/ui/settings_window/tray.rs
unsupported-bba2a8 = Не поддерживается ({ $v0 })

# src/ui/settings_window/tray.rs
unavailable-0c5d75 = Недоступно ({ $v0 })

# src/ui/settings_window/tray.rs
metric = Метрика

# src/ui/settings_window/tray.rs
show = Показывать

# src/ui/settings_window/tray.rs
color = Цвет

# src/ui/settings_window/tray.rs
fixed-color = Фиксированный цвет

# src/ui/settings_window/troubleshoot.rs
troubleshooting-could-not-start = Не удалось начать диагностику

# src/ui/settings_window/troubleshoot.rs
choose-which-installed-ai-tool-should-investigate-the-problem = Выберите установленный ИИ-инструмент для исследования проблемы.

# src/ui/settings_window/troubleshoot.rs
open-terminal = Открыть терминал

# src/ui/settings_window/window.rs
version-is-available = Доступна версия { $version }

# src/ui/settings_window/window.rs
update-now = Обновить сейчас

# src/ui/settings_window/window.rs
missing-a-provider = Не хватает провайдера?

# src/ui/settings_window/window.rs
ask-for-it-or-build-it-yourself = Запросите его или добавьте самостоятельно.

# src/ui/settings_window/window.rs
request-a-provider = Запросить провайдера

# src/ui/settings_window/window.rs
contribute-one = Добавить провайдера

# src/surfaces/tray.rs
disabled = Выключено

# src/update.rs
update-complete = Обновление завершено

# src/update.rs
now-running-version = Установлена версия { $version }.

# src/usage/overview.rs
past-24h = За 24 ч

# application
language = Язык

# application
applies-immediately-to-every-app-window-and-notification-auto-fol = Сразу применяется ко всем окнам и уведомлениям. Авто следует языку интерфейса Windows.

# application
auto-windows = Авто (Windows)

# application
english = English

# application
msg-russian = Русский

# application
codex-minibar-settings = Настройки Codex Minibar

# application
welcome-to-codex-minibar = Добро пожаловать в Codex Minibar

# application
exit = Выйти

# application
update-available-67fd3a = Доступно обновление

# application
name-weekly = { $name }: неделя

# application
tokens-94e0b9 = { $v0 }: { $v1 } токенов

# application
requests-priced = { $v0 ->
    [one] { $v0 } запрос · учтена стоимость { $v1 }
    [few] { $v0 } запроса · учтена стоимость { $v1 }
   *[many] { $v0 } запросов · учтена стоимость { $v1 }
    }

# application
requests = { $v0 ->
    [one] { $v0 } запрос
    [few] { $v0 } запроса
   *[many] { $v0 } запросов
    }

# application
credits-338f52 = КРЕДИТЫ

# application
cloud-session-credits = КРЕДИТЫ ОБЛАЧНОЙ СЕССИИ

# application
name-login-expires-in-days-left = { $days_left ->
    [one] Авторизация { $name } истекает через { $days_left } день
    [few] Авторизация { $name } истекает через { $days_left } дня
   *[many] Авторизация { $name } истекает через { $days_left } дней
    }

# application
name-error = Ошибка { $name }

# application
sessions = { $v0 ->
    [one] { $v0 } сессия
    [few] { $v0 } сессии
   *[many] { $v0 } сессий
    }

# application
api-estimate = Оценка API

# application
start-to-end = { $start } — { $end }

# application
to = { $v0 } — { $v1 }

# application
share-1-of-other = { $share }% от { $v0 } · { $other }

# application
excluded-other = Исключено · { $other }

# application
exclude-from-usage-stats = Нажмите, чтобы исключить из статистики

# application
include-in-usage-stats = Нажмите, чтобы включить в статистику

# application
cost-885dc4 = расхода

# application
tokens-339143 = токенов

# application
sessions-0e5e29 = { $v0 ->
    [one] · { $v0 } сессия
    [few] · { $v0 } сессии
   *[many] · { $v0 } сессий
    }

# application
api-key = API-ключ

# application
api-keys = API-ключи

# application
name-deleted = { $name } удалён.

# application
openrouter-api-key-no-longer-exists = API-ключ OpenRouter больше не существует

# application
openrouter-account-no-longer-exists = Аккаунт OpenRouter больше не существует

# application
credit = { $v0 } кредитов

# application
agy-cli-folder = Папка agy CLI

# application
folder-with-codex-exe-codex-cmd-or-codex-ps1-leave-empty-to-find = Папка с codex.exe, codex.cmd или codex.ps1. Оставьте пустым для автоматического поиска.

# application
folder-with-claude-exe-claude-cmd-or-claude-ps1-leave-empty-to-fi = Папка с claude.exe, claude.cmd или claude.ps1. Оставьте пустым для автоматического поиска.

# application
folder-with-cursor-exe-leave-empty-to-find-it-automatically-usage = Папка с Cursor.exe. Оставьте пустым для автоматического поиска. Использование по-прежнему читается из авторизованного профиля.

# application
folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = Папка с agy.exe, agy.cmd или agy.ps1. Оставьте пустым для автоматического поиска.

# application
folder-with-grok-exe-grok-cmd-or-grok-ps1-leave-empty-to-find-it = Папка с grok.exe, grok.cmd или grok.ps1. Оставьте пустым для автоматического поиска.

# src/ui/settings_window/providers.rs
folder-with-cmdc-cmd-or-cmdc-ps1-leave-empty-to-find-it-automati = Папка с cmdc.cmd или cmdc.ps1. Оставьте пустым для автоматического поиска.

# application
folder-containing-kiro-exe-or-the-executable-itself-leave-empty-t = Папка с Kiro.exe или сам исполняемый файл. Оставьте пустым для автоматического поиска.

# application
folder-containing-kirocrew-exe-or-the-executable-itself-leave-emp = Папка с KiroCrew.exe или сам исполняемый файл. Оставьте пустым для автоматического поиска личных и общих установок.

# application
folder-containing-kiro-cli-exe-or-the-executable-itself-leave-emp = Папка с kiro-cli.exe или сам исполняемый файл. Оставьте пустым для автоматического поиска.

# application
off-45080e = { $v0 } (выкл.)

# application
each-widget-is-one-icon-in-the-notification-area-indicators-show = Каждый виджет — отдельный значок в области уведомлений. Индикаторы показывают лимит провайдера числами, полосами, кольцами или временем сброса.

# application
a-reset-clock-follows-one-quota = Часы сброса отслеживают один лимит.

# application
ai-tool = ИИ-инструмент

# application
msg-7-days = 7 дней

# application
msg-30-days = 30 дней

# application
msg-90-days = 90 дней

# application
yellow = Жёлтый

# application
custom = Свой

# application
not-available-for-manual-credentials-switch-source-to-config-fold = Недоступно для ручной авторизации. Выберите источник «Папка конфигурации».

# application
opencode-s-local-history-is-tracked-by-the-first-opencode-instanc = Локальную историю OpenCode отслеживает первый экземпляр OpenCode.

# application
this-provider-has-no-local-usage-history = У этого провайдера нет локальной истории использования.

# application
this-provider-has-no-session-window-to-start = У этого провайдера нет сессионного лимита для активации.

# application
this-provider-does-not-use-a-config-folder = Этот провайдер не использует папку конфигурации.

# application
could-not-save-provider-settings-error-restoring-its-previous-cre = Не удалось сохранить настройки провайдера ({ $error }) и восстановить прежнюю авторизацию ({ $rollback_error }).

# API key count in the provider header.
api-key-count = { $v0 ->
    [one] { $v0 } API-ключ
    [few] { $v0 } API-ключа
   *[many] { $v0 } API-ключей
    }

# Application copy
widen-home-and-usage-drag-home-blocks-between-columns-provider-ta = Расширяет главную и использование. Перетаскивайте блоки главной между столбцами; вкладки провайдеров остаются компактными.

# Application copy
a-possible-codex-reset-is-scheduled-for-when-in-countdown = Возможный сброс Codex запланирован на { $when } (через { $countdown })

# Application copy
label-possible-reset-on-when-in-countdown = { $label }: возможный сброс { $when } (через { $countdown })

# Application copy
new-codex-reset-info = Новые сведения о сбросе Codex

# Application copy
login-expires-soon = Авторизация { $v0 } скоро истечёт

# Application copy
it-stops-renewing-on-open-minibar-and-choose-sign-in-again = Авторизация перестанет обновляться { $v0 }. Откройте Minibar и выберите «Войти снова».

# Application copy
could-not-clear-usage-data-error = Не удалось очистить данные использования: { $error }

# Application copy
succeeded-at = { $v0 }: успешно в { $v1 }

# Application copy
failed-at-error = { $v0 }: ошибка в { $v1 }: { $error }

# Application copy
key-39df89 = Ключ { $v0 }

# Application copy
expired = Истёк

# Application copy
jan = янв.

# Application copy
feb = февр.

# Application copy
mar = мар.

# Application copy
apr = апр.

# Application copy
may = мая

# Application copy
jun = июн.

# Application copy
jul = июл.

# Application copy
aug = авг.

# Application copy
sep = сент.

# Application copy
oct = окт.

# Application copy
nov = нояб.

# Application copy
dec = дек.

# { $value }% used
quota-percent-used = Использовано { $value }%

# { $value }% left
quota-percent-left = Осталось { $value }%
quota-all = Все
quota-word-left = осталось
quota-word-used = использовано

# { $amount } of { $limit } used
cloud-amount-used = Использовано { $amount } из { $limit }

# { $amount } of { $limit } left
cloud-amount-left = Осталось { $amount } из { $limit }

# Short usage range
range-24h = 24 ч

# Short usage range
range-7d = 7 дн

# Short usage range
range-30d = 30 дн

# Short usage range
range-90d = 90 дн

# Home usage card title
home-usage-title = Расход

# OpenRouter key administration

could-not-reach-openrouter = Не удалось связаться с OpenRouter


openrouter-keys-title = Ключи


openrouter-keys-new = Новый ключ


openrouter-keys-new-title = Новый ключ


openrouter-keys-back = Назад


openrouter-keys-updating = Обновление…


openrouter-keys-loading = Загрузка ключей…


openrouter-keys-load-failed = Не удалось загрузить ключи


openrouter-keys-retry = Повторить


openrouter-keys-empty = У этого аккаунта пока нет ключей.


openrouter-keys-this-app = Это приложение


openrouter-keys-no-limit = Без лимита


openrouter-keys-of-limit = { $amount } из { $limit }


openrouter-keys-resets-daily = сброс ежедневно


openrouter-keys-resets-weekly = сброс еженедельно


openrouter-keys-resets-monthly = сброс ежемесячно


openrouter-keys-expires-on = истекает { $date }


openrouter-keys-expired-on = истёк { $date }


openrouter-keys-today = сегодня { $amount }


openrouter-keys-usage-breakdown = Сегодня { $today } · неделя { $week } · месяц { $month } · всего { $total }


openrouter-keys-show-all = Показать все ключи ({ $count })


openrouter-keys-show-fewer = Свернуть


openrouter-keys-spending-limit = Лимит расходов


openrouter-keys-limit-hint = Оставьте пустым, чтобы не ограничивать.


openrouter-keys-resets = Сброс


openrouter-keys-reset-never = Никогда


openrouter-keys-reset-daily = День


openrouter-keys-reset-weekly = Неделя


openrouter-keys-reset-monthly = Месяц


openrouter-keys-byok = Учитывать BYOK в лимите


openrouter-keys-enabled = Включён


openrouter-keys-delete = Удалить


openrouter-keys-delete-tracked = Minibar также перестанет его отслеживать.


openrouter-keys-saving = Сохранение…


openrouter-keys-delete-title = Удалить «{ $name }»?


openrouter-keys-delete-message = Всё, что использует этот ключ, сразу перестанет работать. Это нельзя отменить, а отключение ключа — можно.


openrouter-keys-keep = Оставить


openrouter-keys-delete-confirm = Удалить ключ


openrouter-keys-deleting = Удаление…


openrouter-keys-name = Название


openrouter-keys-name-placeholder = например, laptop-cursor


openrouter-keys-name-required = Введите название ключа.


openrouter-keys-invalid-amount = Введите сумму в долларах, например 25 или 12.50.


openrouter-keys-expires = Срок действия


openrouter-keys-expires-1-hour = 1 час


openrouter-keys-expires-1-day = 1 день


openrouter-keys-expires-7-days = 7 дней


openrouter-keys-expires-30-days = 30 дней


openrouter-keys-expires-90-days = 90 дней


openrouter-keys-expires-180-days = 180 дней


openrouter-keys-expires-1-year = 1 год


openrouter-keys-expires-never = Бессрочно


openrouter-keys-track = Отслеживать ключ в Minibar


openrouter-keys-create = Создать ключ


openrouter-keys-creating = Создание…


openrouter-keys-created = Ключ создан


openrouter-keys-copy = Скопировать ключ


openrouter-keys-copied = Скопировано


openrouter-keys-done = Готово


openrouter-keys-once-title = Ключ больше не будет показан


openrouter-keys-once-message = OpenRouter показывает новый ключ только один раз. Скопируйте его сейчас.


openrouter-keys-pinned = Окно не закроется, пока вы не нажмёте «Готово».


openrouter-keys-tracking = Добавление ключа в Minibar…


openrouter-keys-tracked = Minibar теперь отслеживает этот ключ.


openrouter-keys-track-failed = Не удалось добавить ключ в Minibar: { $error }


openrouter-keys-no-management-key = У этого аккаунта нет ключа управления.


openrouter-keys-management-key-rejected = OpenRouter отклонил ключ управления. Замените его в настройках.


openrouter-keys-not-a-management-key = Этот ключ не может управлять другими ключами. Используйте ключ управления.


openrouter-keys-key-not-found = Этот ключ больше не существует.


openrouter-keys-untrack = Убрать из приложения


openrouter-keys-untracking = Удаление…


openrouter-keys-untrack-title = Перестать отслеживать «{ $name }»?


openrouter-keys-untrack-message = Minibar забудет этот ключ. В OpenRouter он продолжит работать.


openrouter-keys-tracked-here = Minibar отслеживает этот ключ.


openrouter-keys-manage-hint = Добавьте ключ управления в настройках, чтобы создавать, изменять и удалять ключи.

# src/ui/settings_window/notifications.rs
notification-sounds = Звуки уведомлений

# src/ui/settings_window/notifications.rs
plays-a-short-sound-with-each-notification = Короткий звук при каждом уведомлении

# src/update.rs
update-downloading = Загрузка обновления

# src/update.rs
update-download-progress = { $downloaded } из { $total }

# src/update.rs
update-downloaded = Загружено { $downloaded }

# src/update.rs
update-installing = Установка обновления

# src/update.rs
update-unpacking = Распаковка файлов…

# src/update.rs
update-restarting = Перезапуск Codex Minibar

# src/update.rs
update-restarting-body = Приложение сейчас откроется снова.

# src/ui/settings_window/general.rs
provider-status = Статус провайдеров

# src/ui/settings_window/general.rs
show-provider-incidents = Показывать инциденты провайдеров

# src/ui/settings_window/general.rs
show-provider-incidents-description = Каждые 5 минут проверяет публичные статус-страницы Codex, Claude и Cursor и показывает текущие инциденты в окне
show-provider-incidents-grok-build-description = Каждые 5 минут проверяет публичные статус-страницы Codex, Claude и Grok Build и показывает текущие инциденты в окне

# src/ui/settings_window/general.rs
notify-about-new-incidents = Уведомлять о новых инцидентах

# src/ui/settings_window/general.rs
notify-about-new-incidents-description = Показывает уведомление, когда статус-страница сообщает о новом инциденте у включённого провайдера

# src/ui/popup_window/ui/cards.rs
open-status-page = Открыть статус-страницу
hide-incident = Скрыть инцидент
show-incident = Показать инцидент

# src/surfaces/notifications.rs
provider-incident-title = { $provider }: { $impact }

# src/ui/popup_window/ui/cards.rs
status-since = С { $time }

# src/providers/status.rs
status-impact-maintenance = Техработы

# src/providers/status.rs
status-impact-degraded = Снижение производительности

# src/providers/status.rs
status-impact-partial-outage = Частичный сбой

# src/providers/status.rs
status-impact-major-outage = Крупный сбой

# src/providers/status.rs
status-stage-investigating = Расследуется

# src/providers/status.rs
status-stage-identified = Причина найдена

# src/providers/status.rs
status-stage-monitoring = Наблюдение

# src/providers/status.rs
status-stage-in-progress = Идут

# src/ui/settings_window/notifications.rs
news-and-status = Новости и статус

# src/update/whats_new.rs
no-summary-for-this-version = Для этой версии пока нет сводки. Полный список изменений есть на GitHub.

# src/update/whats_new.rs
couldn-t-load-what-s-new = Не удалось загрузить новинки. Проверьте подключение или откройте список изменений на GitHub.

# src/update/whats_new.rs
full-release-notes = Полный список изменений

# src/ui/settings_window/about.rs
show-what-s-new-after-updating = Показывать новинки после обновления

# src/ui/settings_window/about.rs
a-short-summary-of-the-release-once-it-s-installed = Краткая сводка о версии сразу после установки.

# src/ui/settings_window/about.rs
view = Открыть

# src/ui/settings_window/general.rs
popup-shortcut = Сочетание для popup
popup-shortcut-description = Нажмите его в любом месте Windows, чтобы показать или скрыть popup.
shortcut-not-set = Не задано
press-a-shortcut = Нажмите сочетание…
popup-shortcut-recording-hint = Esc — отмена. Backspace удаляет сочетание.
popup-shortcut-needs-modifier = Добавьте Ctrl, Alt или Win либо используйте F13–F24.
popup-shortcut-in-use = Это сочетание уже занято другим приложением. Выберите другое.
clear-shortcut = Удалить сочетание
taskbar = Панель задач
preview = Предпросмотр
taskbar-page-caption = Живые виджеты использования прямо на панели задач Windows, рядом с часами. Они следуют теме панели задач; щелчок по виджету открывает окно на его провайдере.
taskbar-show-widgets = Показывать виджеты на панели задач
taskbar-show-widgets-description = Рисует виджеты ниже прямо на панели задач Windows.
taskbar-position = Расположение
taskbar-position-description = Где виджеты находятся на панели задач. Начало панели лучше подходит для значков по центру.
taskbar-position-tray = Рядом с областью уведомлений
taskbar-position-start = В начале панели задач
taskbar-widgets = Виджеты
taskbar-no-widgets = Виджетов пока нет
taskbar-no-widgets-description = Добавьте виджет, чтобы показать лимит на панели задач.
taskbar-show-provider-icon = Показывать значок провайдера
taskbar-style-glance = Сводка
taskbar-style-glance-hint = Значок провайдера и две строки текста, как кнопка погоды.
taskbar-style-rings-hint = Кольцо прогресса для каждого лимита со значением рядом.
taskbar-style-bars-hint = Тонкие полосы прогресса рядом со значком провайдера.
taskbar-menu-open = Открыть Codex Minibar
taskbar-menu-settings = Настройки виджетов панели задач
taskbar-menu-hide = Скрыть виджеты с панели задач
taskbar-card-left = Осталось { $value }
taskbar-card-used = Использовано { $value }
taskbar-card-resets = Сброс через { $time } · { $clock }
taskbar-card-no-data = Ожидание данных
short-5h = 5ч
short-7d = 7д
taskbar-style-nested = Вложенные кольца
taskbar-style-dials = Циферблаты
taskbar-style-meters = Шкалы
taskbar-style-nested-hint = Концентрические кольца на месте одного, при желании со значениями рядом.
taskbar-style-dials-hint = Маленькое кольцо на каждую квоту с числом внутри.
taskbar-style-meters-hint = Тонкие столбики уровня, как индикатор заряда.
taskbar-show-provider-icon-description = Значок провайдера в начале виджета.
taskbar-show-labels = Показывать подписи
taskbar-show-labels-description = Короткие названия вроде 5ч и 7д рядом со значениями.
taskbar-show-values = Показывать проценты
taskbar-show-values-description = Проценты квот на виджете.
taskbar-show-account-count = Показывать доступные аккаунты
taskbar-show-account-count-description = Сколько аккаунтов в группе ещё имеют остаток квоты (например, 2/3).
taskbar-show-pace = Показывать темп
taskbar-show-pace-description = Отметка, где было бы использование сейчас при равномерном расходе.
taskbar-show-pace-percentage = Показывать темп в процентах
taskbar-show-pace-percentage-description = Показывает, насколько расход квоты выше или ниже ожидаемого при равномерном использовании.
taskbar-color-pace = Выделять индикатор темпа цветом
taskbar-color-pace-description = Красный цвет означает дефицит, зелёный — запас.
taskbar-pace-sign = Знак отклонения от темпа
taskbar-pace-sign-deficit = + при дефиците
taskbar-pace-sign-reserve = + при запасе
taskbar-all-accounts = Объединить все аккаунты
taskbar-all-accounts-description = Показывает итог по всем включённым аккаунтам этого провайдера: средний остаток и сколько аккаунтов ещё с квотой. Во всплывающем окне — каждый аккаунт.
taskbar-all-accounts-title = { $provider } · все аккаунты
taskbar-accounts-free = Аккаунтов с квотой: { $free } из { $total }
taskbar-accounts-next = Следующий вернётся через { $time } · { $clock }
taskbar-menu-edit = Изменить этот виджет
taskbar-content = Содержимое
taskbar-content-hint = Что виджет пишет рядом с графикой.
taskbar-reset-time = Время сброса
taskbar-reset-time-description = Когда сбросится каждая квота.
taskbar-reset-off = Не показывать
taskbar-reset-countdown = Сколько осталось
taskbar-reset-clock = Время на часах
taskbar-cycle = Переключать виджеты колесом мыши
taskbar-cycle-description = Показывает один виджет за раз; прокрутите колесо над ним, чтобы переключиться на следующий.
taskbar-card-tokens = { $count } токенов
taskbar-click = По щелчку открывать
taskbar-click-description = Какую страницу попапа открывает щелчок по виджету.
taskbar-click-nearest = Главную, а если провайдера там нет — его вкладку
taskbar-click-tab = Вкладку провайдера
taskbar-click-home = Главную

# src/ui/settings_window/notifications.rs
follow-do-not-disturb = Пауза в режиме «Не беспокоить»

# src/ui/settings_window/notifications.rs
follow-do-not-disturb-description = Пока в Windows включён режим «Не беспокоить» или фокусировка, уведомления пропускаются, а звуки отключены. Результаты ваших действий по-прежнему показываются.

# src/ui/settings_window/advanced.rs
performance = Производительность

# src/ui/settings_window/advanced.rs
game-mode = Игровой режим

# src/ui/settings_window/advanced.rs
game-mode-description = Реже проверяет лимиты и статистику, работает с низким приоритетом и приостанавливает уведомления. «Автоматически» включает его, когда игра выходит на передний план, и держит, пока она не закроется.

# src/settings.rs
game-mode-off = Выключен

# src/settings.rs
game-mode-automatic = Автоматически

# src/settings.rs
game-mode-always = Всегда

# src/ui/settings_window/notifications.rs
notify-game-mode-changes = Смена игрового режима

# src/ui/settings_window/notifications.rs
notify-game-mode-changes-description = Сообщает, когда игровой режим включается или выключается

# src/surfaces/notifications.rs
game-mode-on-title = Игровой режим включён

# src/surfaces/notifications.rs
game-mode-on-body = Лимиты проверяются реже, уведомления приостановлены

# src/surfaces/notifications.rs
game-mode-on-game-body = Запущена { $game }. Лимиты проверяются реже, уведомления приостановлены

# src/surfaces/notifications.rs
not-a-game = Это не игра

# src/ui/settings_window/advanced.rs
add-a-game = Добавить игру

# src/ui/settings_window/advanced.rs
add-a-game-description = Игры, известные Xbox Game Bar, и игры из Steam, Epic, GOG и Xbox определяются сами. Здесь можно добавить любую другую программу.

# src/ui/settings_window/advanced.rs
never-a-game-path = Никогда не игра · { $path }

# src/surfaces/notifications.rs
game-mode-off-title = Игровой режим выключен

# src/surfaces/notifications.rs
game-mode-off-body = Обычные проверки и уведомления возобновлены

# src/ui/settings_window/command_palette.rs
command-palette = Command Palette

# src/ui/settings_window/command_palette.rs
stream-deck = Stream Deck

# src/ui/settings_window/command_palette.rs
install = Установить

# src/ui/settings_window/command_palette.rs
cmdpal-extension = Расширение Command Palette

# src/ui/settings_window/command_palette.rs
cmdpal-description = Добавляет Minibar в PowerToys Command Palette: введите название провайдера, чтобы увидеть лимиты, или закрепите бэнды в доке. Для установки нужно подтверждение администратора.

# src/ui/settings_window/command_palette.rs
cmdpal-installed-hint = Установлено. Введите «minibar» или название провайдера в Command Palette либо закрепите бэнды через «Изменить док».

# src/ui/settings_window/command_palette.rs
cmdpal-downloading = Загрузка расширения…

# src/ui/settings_window/command_palette.rs
cmdpal-installing = Ожидание установщика. Подтвердите запрос администратора, чтобы продолжить.

# src/ui/settings_window/command_palette.rs
cmdpal-installing-short = Установка…

# src/ui/settings_window/command_palette.rs
cmdpal-removing = Удаление расширения…

# src/ui/settings_window/command_palette.rs
cmdpal-failed = Не удалось установить или удалить расширение.

# src/ui/settings_window/command_palette.rs
cmdpal-reinstall = Переустановить

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands = Бэнды дока

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands-caption = Каждый бэнд появляется в настройках дока Command Palette. Закрепите его через «Изменить док» и выберите место.

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands = Нет бэндов

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands-description = Добавьте бэнд, чтобы закрепить лимиты провайдера в доке.

# src/ui/settings_window/command_palette.rs
cmdpal-add-band = Добавить бэнд

# src/ui/settings_window/command_palette.rs
cmdpal-band = Бэнд { $v0 }

# src/ui/settings_window/command_palette.rs
cmdpal-band-removed = Бэнд удалён

# src/ui/settings_window/command_palette.rs
cmdpal-remove-band = Удалить бэнд

# src/ui/settings_window/command_palette.rs
cmdpal-content-hint = Док показывает бэнд как заголовок над подзаголовком.

# src/ui/settings_window/command_palette.rs
cmdpal-indicators-hint = До 2 квот: одна занимает заголовок и подзаголовок, две — по строке.

# src/ui/popup_window/ui/cards.rs
tibo-banked-reset = Банк-сброс Tibo™

# src/ui/popup_window/ui/cards.rs
banked-reset-credit = Сохранённый сброс

# src/ui/popup_window/ui/cards.rs
before-when = До { $when }

# src/ui/popup_window/ui/cards.rs
time-ago = { $time } назад

# src/ui/popup_window/ui/cards.rs
new-codex-banked-reset-info = Новые сведения о сохранённом сбросе Codex

# src/ui/popup_window/ui/cards.rs
a-possible-codex-reset-is-expected-before-when-within-countdown = Возможный сброс Codex ожидается до { $when } (в течение { $countdown })

# src/ui/popup_window/ui/cards.rs
label-possible-reset-before-when-within-countdown = { $label }: возможный сброс до { $when } (в течение { $countdown })

# src/ui/popup_window/ui/cards.rs
time-late = опоздание { $time }

# Floating usage panel
popup-floating = Плавающая панель
linux-popup-keep-open = Оставлять открытой
linux-popup-keep-open-description = Не закрывать панель при переключении приложений. В Wayland нажмите правой кнопкой на заголовок панели и выберите «Поверх остальных» в системном меню окна, если этот пункт доступен.
linux-popup-unpin = Открепить панель
popup-floating-description = Панель остаётся открытой; перетаскивайте её за заголовок в любое место или на другой монитор.
popup-always-on-top = Поверх всех окон
popup-always-on-top-description = Показывать панель поверх других приложений и не закрывать при переключении между ними.
popup-position = Положение панели
popup-position-description = Положение сохраняется между запусками.
popup-reset-position = Сбросить положение
popup-placement = Положение окна
popup-placement-description = Где окно открывается на экране. Автоматически: рядом с областью уведомлений или панелью задач.
popup-placement-auto = Автоматически
popup-placement-top-left = Сверху слева
popup-placement-top-center = Сверху по центру
popup-placement-top-right = Сверху справа
popup-placement-bottom-left = Снизу слева
popup-placement-bottom-center = Снизу по центру
popup-placement-bottom-right = Снизу справа
linux-popup-placement-description = Где окно открывается на экране.
linux-popup-placement-wayland = На Wayland место для окон выбирает рабочий стол, поэтому настройка действует только в сеансах X11.
popup-drag-header = Перетащите, чтобы переместить
popup-close = Закрыть панель

show-popup-action-bar = Показывать панель действий попапа
show-popup-action-bar-description = Показывать название приложения и кнопки действий в обычном попапе. В плавающей панели эта строка видна всегда.

# src/ui/settings_window/activation.rs
use-banked-resets-automatically = Автоматически использовать запасные сбросы

# src/ui/settings_window/activation.rs
spends-a-banked-reset-shortly-before-it-expires = Применяет запасной сброс незадолго до его истечения, чтобы он не сгорел. Пропускается, пока в лимитах нечего сбрасывать.

# src/ui/settings_window/activation.rs
use-before-expiry = Применять до истечения

# src/ui/settings_window/activation.rs
how-long-before-a-banked-reset-expires-it-is-applied = За сколько до истечения запасного сброса он будет применён.

# src/ui/settings_window/providers/page.rs
automatic-resets = Автоматические сбросы

# src/app/auto_reset.rs
banked-reset-applied-automatically = Запасной сброс применён автоматически

# src/providers/instances.rs
this-provider-has-no-banked-resets = У этого провайдера нет запасных сбросов.

# src/app/auto_reset.rs
banked-reset-applies-in-minutes = Запасной сброс будет применён через { $minutes } мин

# src/ui/settings_window/notifications.rs
before-an-automatic-reset = Перед автоматическим сбросом

# src/ui/settings_window/notifications.rs
warns-before-a-banked-reset-is-applied-automatically = Предупреждает за 10 минут до автоматического применения запасного сброса.

# src/app/auto_reset.rs
apply-reset-now = Применить сейчас

# src/app/auto_reset.rs
skip-automatic-reset = Отменить

# src/app/auto_reset.rs
banked-reset-applied = Запасной сброс применён

# src/ui/settings_window/providers/page.rs
claude-other-account-needs-cli = Дополнительным аккаунтам Claude нужен Claude Code CLI. Встроенная копия в приложении Claude обслуживает только аккаунт самого приложения.
# src/surfaces/tray.rs
linux-no-tray-title = Системный трей не найден

# src/surfaces/tray.rs
linux-no-tray-body = Включите расширение AppIndicator, чтобы видеть Codex Minibar на панели. Запустите Codex Minibar ещё раз, чтобы открыть его.

# src/ui/settings_window/general.rs
start-at-login = Запускать при входе в систему

# src/ui/settings_window/general.rs
linux-popup-shortcut-description = Добавьте в настройках клавиатуры рабочего стола своё сочетание клавиш, запускающее эту команду, чтобы показывать и скрывать окно.
linux-popup-shortcut-native-description = Сохраняется в настройках клавиатуры рабочего стола. Изменения применяются сразу.
linux-popup-shortcut-choose = Задать сочетание
linux-popup-shortcut-dialog-hint = Нажмите нужное сочетание клавиш. Оно сохранится как пользовательское сочетание в настройках клавиатуры рабочего стола.
linux-popup-shortcut-needs-modifier = Добавьте Ctrl, Alt или Super либо используйте F13–F24.
linux-popup-shortcut-save-failed = Рабочий стол не принял сочетание. Повторите попытку или добавьте команду в его настройках клавиатуры.

# src/ui/settings_window/general.rs
copy-command = Скопировать команду

# src/ui/settings_window/general.rs
command-copied = Команда скопирована

# src/ui/settings_window/about.rs
linux-about-tagline = Бесплатный компаньон с открытым кодом для лимитов, сбросов и расходов AI-подписок прямо в системном трее.

# src/ui/settings_window/advanced.rs
linux-save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = Сохраняет все настройки в файл .toml. Сохранённые ключи остаются зашифрованными на этом компьютере.

# src/ui/settings_window/appearance.rs
linux-windows = Системный

# src/ui/settings_window/appearance.rs
linux-windows-follows-your-system-accent = «Системный» следует акцентному цвету рабочего стола.

# src/ui/settings_window/appearance.rs
linux-windows-default = Системный по умолчанию

# src/ui/settings_window/appearance.rs
linux-popup-theme-description = Меняет только всплывающее окно. Настройки сохраняют свой вид.

# src/ui/settings_window/appearance.rs
linux-glide-transitions-in-the-popup-and-settings-windows-own-animation = Плавные переходы во всплывающем окне и настройках. Настройка анимации рабочего стола тоже учитывается.

# src/ui/settings_window/providers/dialog.rs
linux-saved-in-windows-user-storage-never-in-the-settings-file = Шифруется ключом из системной связки ключей и никогда не попадает в файл настроек.

# src/ui/settings_window/providers/dialog.rs
linux-credential-saved-in-windows-user-storage = Учётные данные сохранены и зашифрованы системной связкой ключей.

# src/ui/settings_window/providers/dialog.rs
linux-api-key-saved-in-windows-user-storage = API-ключ сохранён и зашифрован системной связкой ключей.

# src/ui/settings_window/providers/page.rs
linux-saved-in-windows-user-storage = Зашифровано системной связкой ключей

# src/ui/settings_window/general.rs
linux-applies-immediately-to-every-app-window-and-notification-auto-fol = Сразу применяется ко всем окнам и уведомлениям. Авто следует языку системы.

# src/ui/settings_window/providers/dialog.rs
linux-runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = Запускает собственный вход Claude Code для { $name }, передавая папку конфигурации как CLAUDE_CONFIG_DIR. Авторизация остаётся в этой папке, и Claude Code обновляет её.

# src/ui/settings_window/advanced.rs
linux-add-a-game-description = Игры, запущенные через Steam, и игры из библиотек Steam или Heroic определяются сами. Любую другую программу добавьте здесь.
# src/ui/settings_window/providers.rs
linux-reads-subscription-quota-from-your-existing-official-agy-windows = Читает лимиты подписки из существующей официальной авторизации agy.
linux-folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = Папка с исполняемым файлом agy. Оставьте пустым для автоматического поиска.

linux-folder-with-grok-cli = Папка с исполняемым файлом grok. Оставьте пустым для автоматического поиска.
linux-folder-with-command-code-cli = Папка с command-code или cmd. Оставьте пустым для автоматического поиска.

usage-currency = Валюта расходов
usage-currency-description = Все расходы, включая историю, отображаются по последнему доступному курсу.
currency-unavailable = Курс недоступен; показаны USD
currency-cached = Сохранённый курс
currency-latest = Последний курс
currency-usd = Валюта расходов: USD
currency-daily-cost = Расходы за день в выбранной валюте
currency-cost-by-model = Расходы по моделям
no-matching-currencies = Нет подходящих валют
currency-symbol = Символ валюты
currency-symbol-description = Показывается как введён, вместе с пробелами. Оставьте пустым для стандартного.
currency-symbol-position = Положение символа
currency-symbol-before = Перед суммой
currency-symbol-after = После суммы
currency-source = Курсы от Exchange Rate API
reads-workbuddy-token-history-from-your-local-workbuddy-transcripts = Читает историю токенов из локальных журналов сеансов WorkBuddy.

freebuff-daily-hours = Часы на день
freebuff-wallet = Кошелёк
freebuff-cli-folder = Папка Freebuff CLI
freebuff-cli-folder-description = Папка с исполняемым файлом Freebuff. Оставьте поле пустым для автоматического поиска.
freebuff-sign-in-found = На этом устройстве найден вход в Freebuff.
freebuff-sign-in-required = Откройте Freebuff и войдите в аккаунт.
freebuff-runtime-description = Показывает часы на день и баланс кошелька из вашего аккаунта Freebuff.
freebuff-sign-in-rejected = Freebuff отклонил вход. Снова войдите в Freebuff.
freebuff-keychain-unavailable = Не удалось прочитать токен Freebuff из системного хранилища учётных данных.
freebuff-quota-unavailable = Freebuff не вернул квоту для этого аккаунта.

muse-cli-folder = Папка Muse Code CLI
muse-cli-folder-description = Папка с исполняемым файлом muse. Оставьте поле пустым для автоматического поиска.
muse-sign-in-found = На этом устройстве найден вход в Muse Code.
muse-sign-in-required = Выполните `muse login`, чтобы войти в Muse Code.
muse-runtime-description = Читает тариф Muse Code, использование за 5 часов и неделю и историю токенов из входа в Muse Code CLI.
muse-sign-in-rejected = Muse Code отклонил вход. Снова выполните `muse login`.
muse-device-login-required = Muse Code требует входа с устройства. Снова выполните `muse login`.
muse-keychain-unavailable = Не удалось прочитать токен Muse Code из системного хранилища учётных данных.
muse-payment-required = Muse Code требует способ оплаты. Завершите настройку оплаты на dev.meta.ai.
muse-no-subscription = Для этого входа нет активной подписки Muse Code.

add-activation-provider-in-providers-first = Сначала добавьте Codex, Claude или Antigravity в разделе «Провайдеры».
quota-pool = Пул квоты
both = Оба
provider-pool-label = { $provider } · { $pool }
automatic-activation-pool = Автоматическая активация · { $pool }

quota-history = История квоты
quota-history-reset = Сброс квоты
quota-history-before = Было { $value }
quota-history-since = Без изменений с { $when }
quota-history-gap = Нет замеров
quota-zoom-in = Приблизить
quota-zoom-out = Отдалить
quota-zoom-help = Крути колесо для изменения масштаба. Перетаскивай график для прокрутки. Двойной щелчок приближает или возвращает весь график.
quota-history-summary = Средний расход { $average }% · Лимит исчерпан в { $hits } из { $total } периодов
quota-history-summary-left = Средний остаток { $average }% · Лимит исчерпан в { $hits } из { $total } периодов

taskbar-hover = Виджет
taskbar-hover-description = Выберите карточки для главной, вкладки провайдера и окна при наведении на виджет панели задач.

account-group = Группа аккаунтов
group-overview = Обзор
account-group-hint = Объедините лимиты выбранных аккаунтов этого провайдера.
create-account-group = Создать группу
account-group-required = Введите название группы и выберите хотя бы один доступный аккаунт.
account-group-exists = У этого провайдера уже есть группа с таким названием.
disband-account-group = Расформировать группу
disband-account-group-confirm = Группа «{$name}» будет удалена. Все аккаунты ({$count}) останутся доступны по отдельности — их настройки и история использования сохранятся. Привязанные к группе виджеты будут отключены.
account-group-disbanded = Группа «{$name}» расформирована
account-group-shared = Общая (по умолчанию)
account-group-standalone = Отдельно
show-group-on-home = Показывать общий блок группы на главной
show-group-on-home-hint = Показывает суммарные лимиты всех аккаунтов этой группы на главной вкладке.
combine-group-in-usage = Объединять группу в Usage
combine-group-in-usage-hint = Суммирует аккаунты этой группы в одну запись в виджете Usage на главной и на вкладке Usage.
show-account-individually-on-home = Показывать этот аккаунт отдельно на главной
show-account-individually-on-home-hint = Добавляет отдельную карточку этого аккаунта на главную рядом с общим блоком или вместо него.

home-widgets = Виджеты главной
home-widgets-hint = Перетащите виджеты на главную, чтобы добавить, или обратно сюда, чтобы убрать.
home-widgets-hint-wayland = Нажмите на виджет, чтобы добавить на главную, или × на главной, чтобы убрать.
home-widget-added = Добавлено
home-widget-remove = Убрать с главной
home-widget-drop-to-add = Отпустите здесь, чтобы добавить на главную
home-widget-drop-to-remove = Отпустите здесь, чтобы убрать с главной
home-widget-sample = Пример
home-empty-title = На главной пока пусто
home-empty-hint = Откройте редактирование главной, чтобы добавить виджеты.

# src/providers/registry.rs (beta providers)
beta = Бета
beta-provider-tooltip = Новый провайдер в Minibar, ещё мало проверен на реальных аккаунтах. Если что-то выглядит неправильно, сообщите на GitHub.
premium-requests = Премиум-запросы
chat = Чат
mcp-tools = MCP
edit-predictions = Предсказания правок
github-token = Токен GitHub
minibar-forgets-the-saved-token-of-name-copilot = Minibar забудет сохранённый токен { $v0 }. Он продолжит работать со входом в Copilot в вашем редакторе.
minibar-forgets-the-saved-key-of-name = Minibar забудет сохранённый ключ { $v0 }.
api-key-from-the-environment = API-ключ из переменной окружения
copilot-editor-sign-in = Вход в Copilot в вашем редакторе
zed-sign-in = Вход в редакторе Zed
copilot-provider-description = Читает квоты Copilot на премиум-запросы и чат из входа в Copilot в редакторе или по токену GitHub.
zai-provider-description = Читает 5-часовую, недельную и MCP-квоты Z.ai GLM Coding Plan по API-ключу.
kimi-provider-description = Читает 5-часовую, недельную и месячную квоты Kimi Code по API-ключу Kimi Code.
deepseek-provider-description = Читает баланс DeepSeek API по API-ключу.
zed-provider-description = Читает предсказания правок и тариф Zed из входа в редакторе Zed.
needs-a-copilot-sign-in-or-a-github-token = Нужен вход в Copilot или токен GitHub
needs-a-github-token = Нужен токен GitHub
sign-in-to-zed-first = Сначала войдите в Zed
using-the-zed-editor-sign-in = Используется вход в редакторе Zed
using-the-copilot-sign-in-from-your-editor = Используется вход в Copilot из редактора
using-an-api-key-from-the-environment = Используется API-ключ из переменной окружения
optional-only-needed-without-a-copilot-sign-in-in-your-editor = Необязательно. Нужно, только если в редакторе нет входа в Copilot.
add-the-api-key-of-the-account-to-track-or-set-env = Добавьте API-ключ отслеживаемого аккаунта или задайте { $env } перед запуском Minibar.
found-a-copilot-sign-in-on-this-pc = На этом ПК найден вход в Copilot.
not-found-sign-in-to-copilot-in-your-editor-or-add-a-token-later = Не найдено. Войдите в Copilot в редакторе или добавьте токен GitHub позже.
found-an-api-key = Найден API-ключ.
add-its-api-key-in-providers-after-setup = Добавьте API-ключ в разделе «Провайдеры» после настройки.
found-a-zed-sign-in-on-this-pc = На этом ПК найден вход в Zed.
not-found-sign-in-to-zed-before-enabling-it = Не найдено. Войдите в Zed, прежде чем включать.
daily-requests = Запросы за день
tokens-per-minute = Токены / мин
groq-provider-description = Читает заголовки дневных лимитов запросов и минутных лимитов токенов по выбранной модели из GroqCloud по API-ключу (тратит 1 запрос на обновление).
groq-model = Модель
groq-model-description = Модель, для которой запрашиваются лимиты. Если пусто — llama-3.1-8b-instant.
github-cli-sign-in = Вход в GitHub CLI
using-github-cli-sign-in = Используется вход в GitHub CLI
kimi-code-cli-sign-in = Вход в Kimi Code CLI
using-kimi-code-cli-sign-in = Используется вход в Kimi Code CLI
optional-only-needed-without-kimi-cli-or-env = Необязательно. Нужно, только если нет входа в Kimi Code CLI или KIMI_CODE_API_KEY.
