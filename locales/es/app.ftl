# Codex Minibar — es
# Full Fluent catalog; parameters and technical names remain unchanged.

luna-reserve = Reserva Luna

on-pace = Al ritmo previsto

delta-in-deficit = Déficit del { $delta }%

delta-in-reserve = Reserva del { $delta }%

msg-5-hour-limit-started = Límite de 5 horas iniciado

msg-5-hour-limit-reset-and-activated = Límite de 5 horas restablecido y activado

msg-5-hour-limit-reset = Límite de 5 horas restablecido

weekly-limit-reset = Límite semanal restablecido

name-5-hour = { $name } · 5 horas

label-limit-is-low = El límite de { $label } está bajo

expired-at-time = caducó a las { $time }

expired-at-time-6c39ff = caducó a las { $time } { $v0 }

never = Nunca

unlimited = Ilimitado

unavailable = No disponible

days-d-hours-h = { $days }d { $hours }h

days-d = { $days }d

hours-h-minutes-m = { $hours }h { $minutes }min

hours-h = { $hours }h

minutes-m = { $minutes }min

waiting-for-first-update = Esperando la primera actualización

just-now = ahora mismo

seconds-seconds-ago = hace { $seconds } segundos

minutes-ago = { $v0 ->
    [one] hace { $v0 } minuto
   *[other] hace { $v0 } minutos
    }

updated-elapsed = Actualizado { $elapsed }

the-request-timed-out-try-refreshing-again = La solicitud agotó el tiempo de espera. Intenta actualizar de nuevo.

the-secure-connection-could-not-be-verified-see-log-for-details = No se pudo verificar la conexión segura. Consulta el Registro para ver los detalles.

the-provider-closed-the-connection-try-refreshing-again = El proveedor cerró la conexión. Intenta actualizar de nuevo.

the-provider-s-address-could-not-be-resolved-check-your-connectio = No se pudo resolver la dirección del proveedor. Comprueba tu conexión.

could-not-connect-to-the-provider-check-your-connection-and-try-a = No se pudo conectar con el proveedor. Comprueba tu conexión e inténtalo de nuevo.

the-management-key-was-rejected-update-it-in-settings = Se rechazó la clave de administración. Actualízala en Configuración.

authentication-failed-sign-in-again-or-update-the-provider-key = Error de autenticación. Vuelve a iniciar sesión o actualiza la clave del proveedor.

access-denied-by-the-provider-http-403 = El proveedor denegó el acceso (HTTP 403).

too-many-requests-wait-a-few-minutes-before-refreshing-again = Demasiadas solicitudes. Espera unos minutos antes de actualizar de nuevo.

the-provider-is-temporarily-unavailable-try-again-later = El proveedor no está disponible temporalmente. Inténtalo más tarde.

the-provider-rejected-the-request-see-log-for-details = El proveedor rechazó la solicitud. Consulta el Registro para ver los detalles.

the-requested-resource-was-not-found-see-log-for-details = No se encontró el recurso solicitado. Consulta el Registro para ver los detalles.

the-provider-returned-an-unexpected-response-try-refreshing-again = El proveedor devolvió una respuesta inesperada. Intenta actualizar de nuevo.

the-request-failed-see-log-for-details = La solicitud falló. Consulta el Registro para ver los detalles.

input = Entrada

cache = Caché

output = Salida

input-uncached = Entrada (sin caché)

cached-input = Entrada en caché

value-partially-priced = { $value } (precio parcial)

could-not-load-model-data-error = No se pudieron cargar los datos de los modelos: { $error }

usage-activity = Actividad de uso

waiting-for-cursor-s-usage-export-refresh-to-retry = Esperando la exportación de uso de Cursor. Actualiza para reintentar.
grok-build-waiting-for-export = Esperando la exportación de uso de Grok Build. Actualiza para reintentar.

model-data-unavailable = Datos de modelos no disponibles

loading-models = Cargando modelos…

no-model-data = Sin datos de modelos

no-usage-data = Sin datos de uso

no-series-selected = Ninguna serie seleccionada

no-tokens-in-this-period = Sin tokens de { $v0 } en este período

loading-model-breakdown = Cargando desglose por modelo

group-tokens-or-cost-by-model = Agrupar tokens o coste por modelo

model = Modelo

# src/ui/popup_window/ui/usage.rs
project = Proyecto

# src/usage/overview.rs
unknown-project = Proyecto desconocido
active-threads = Hilos activos
no-active-threads = No hay hilos activos
checking-threads = Buscando hilos activos…

# src/ui/popup_window/ui/usage.rs
no-project-usage = No hay datos de proyectos en este periodo

tokens = Tokens

cost = Coste

no-cost-data-for-this-period = Sin datos de costes para este período

no-token-data-for-this-period = Sin datos de tokens para este período

daily-cost-in-usd = Coste diario en USD

daily-token-volume = Volumen diario de tokens

of-total-models-scroll-for-more = { $v0 }–{ $v1 } de { $total } modelos · Desplázate para ver más

cost-usd-by-model = Coste (USD) por modelo

tokens-by-model = Tokens por modelo

today = Hoy

last-period-days = Últimos { $period } días

no-data = Sin datos

loading-usage-statistics = Cargando estadísticas de uso…

available-balance = Saldo disponible

resets-in = Se restablece en

session-not-started = No iniciada

expires-in = Caduca en

usage = Uso:

remove-key = Eliminar clave

count-banked-resets = { $count ->
    [one] { $count } restablecimiento
   *[other] { $count } restablecimientos
    }

available-to-use = Disponible para usar

no-expiration-date = Sin fecha de caducidad

banked-reset = Restablecimiento acumulado { $v0 }

codex-limits = Límites de Codex

open-announcement-source = Abrir la fuente del anuncio

source-not-provided = Fuente no proporcionada

tibo-reset = Tibo Reset™

home = Inicio

usage-0bb186 = Uso

settings = Configuración

install-update = Instalar actualización

refreshing-limits-and-usage = Actualizando límites y uso…

updated = Actualizado{ " " }

refresh-last-updated-relative = Actualizar · Última actualización { $relative }
refresh-provider = Actualizar { $provider }

# src/ui/popup_window/ui/footer.rs
popup-pin = Fijar encima y mantener abierto
popup-unpin = Desfijar y cerrar al perder el foco

edit-home = Editar inicio
home-card-layout = Diseño
home-card-layout-cards = Tarjetas
home-card-layout-lines = Líneas
home-card-layout-rings = Anillos
home-card-layout-tiles = Mosaicos
home-card-layout-classic = Clásico
drag-to-reorder = Arrastra para reordenar

drop-here = Suelta aquí

usage-stats = Estadísticas de uso

loading-usage = Cargando uso…

update-failed = Error de actualización

something-went-wrong = Algo salió mal

no-providers-enabled = Ningún proveedor activado

turn-one-on-in-settings-providers = Activa uno en Configuración > Proveedores.

sign-in-again-to-keep-limits-updating = Vuelve a iniciar sesión para seguir actualizando los límites.

sign-in-again = Volver a iniciar sesión

total = Total

enable-a-provider-in-settings-and-include-it-in-usage-stats-to-se = Activa un proveedor en Configuración e inclúyelo en Estadísticas de uso para ver el uso local de la API.

hourly-cost = Coste por hora

hourly-processed-tokens = Tokens procesados por hora

no-activity-in-this-range = Sin actividad en este intervalo

day = Día

breakdown = Desglose

totals = Totales

processed-tokens = Tokens procesados

uncached-input = Entrada sin caché

cache-savings = Ahorro con caché

share = Proporción

hour = Hora

sat = Sáb

sun = Dom

msg-5h-session = Sesión de 5h

weekly = Semanal

cursor-models = Modelos de Cursor

other-models = Otros modelos

all-models = Todos los modelos

grok-bot = Grok Bot

monthly = Mensual

spending-limit = Límite de gasto

gemini = Gemini

claude-gpt = Claude + GPT

# src/providers/registry.rs
gemini-5h = Gemini 5h

# src/providers/registry.rs
gemini-weekly = Gemini semanal

# src/providers/registry.rs
claude-gpt-5h = Claude + GPT 5h

# src/providers/registry.rs
claude-gpt-weekly = Claude + GPT semanal

credits = Créditos

monthly-credits = Créditos mensuales

codex = Codex

claude = Claude

cursor = Cursor

opencode-zen = OpenCode Zen

opencode-go = OpenCode Go

openrouter = OpenRouter

antigravity = Antigravity

grok = Grok

kiro = Kiro

banked-resets = Restablecimientos acumulados

usage-stats-7b9e1a = Estadísticas de uso

spending = Gastos

separate-tabs = Pestañas separadas

grouped-switcher = Agrupado, con selector

grouped-all-accounts = Agrupado, todas las cuentas

openrouter-account = Cuenta de OpenRouter

yesterday = Ayer

history-retention-must-be-between-1-and-365-days = la retención del historial debe ser de entre 1 y 365 días

session-low-usage-threshold-must-be-between-1-and-99-percent = el umbral de uso bajo de la sesión debe ser de entre el 1 y el 99 por ciento

weekly-low-usage-threshold-must-be-between-1-and-99-percent = el umbral de uso bajo semanal debe ser de entre el 1 y el 99 por ciento

check-github-for-a-new-version = Buscar una nueva versión en GitHub

checking-for-updates = Buscando actualizaciones…

you-re-up-to-date = Tienes la última versión

update-available = Actualización { $v0 } disponible

installing-update = Instalando actualización…

couldn-t-check-for-updates = No se pudieron buscar actualizaciones

version = Versión { $v0 }

about-tagline = Compañero gratuito y de código abierto para los límites de uso, reinicios y gastos de tus suscripciones de IA, en la bandeja de Windows.

a-new-release-is-ready-to-install = Hay una nueva versión lista para instalar.

what-s-new = Novedades

update = Actualizar

check-for-updates = Buscar actualizaciones

check-for-updates-on-startup = Buscar actualizaciones al iniciar

notify-when-a-new-version-is-found = Notificar cuando se encuentre una nueva versión

github = GitHub

source-code = Código fuente

releases = Versiones

see-what-s-new = Ver novedades

report-an-issue = Informar de un problema

found-a-bug = ¿Encontraste un error?

author = Autor

updates = Actualizaciones

resources = Recursos

mon = Lun

tue = Mar

wed = Mié

thu = Jue

fri = Vie

every-day = Todos los días

weekdays = Días laborables

weekends = Fines de semana

no-days = Ningún día

start-5-hour-sessions-automatically = Iniciar sesiones de 5 horas automáticamente

starts-a-new-session-as-soon-as-a-window-is-available-instead-of = Inicia una nueva sesión en cuanto hay una ventana disponible, sin esperar tu primera solicitud. Cada cuenta usa su propio inicio de sesión.

add-codex-or-claude-in-providers-first = Primero añade Codex o Claude en Proveedores.

off-in-providers = Desactivado en Proveedores

quiet-periods = Períodos de pausa

don-t-auto-start-sessions-during-these-times = No iniciar sesiones automáticamente durante estos horarios.

add = Añadir

all-day = Todo el día

from = Desde

until = Hasta

scheduled-activations = Activaciones programadas

start-a-5-hour-session-at-a-set-time = Iniciar una sesión de 5 horas a una hora determinada.

time = Hora

turn-on-codex-or-claude-in-providers-first-with-a-config-folder-l = Primero activa Codex, Claude o Antigravity en Proveedores.

no-quiet-periods-yet = Aún no hay períodos de pausa.

no-scheduled-activations-yet = Aún no hay activaciones programadas.

unknown-provider = Proveedor desconocido

remove-quiet-period = Eliminar período de pausa

remove-activation = Eliminar activación

provider = Proveedor

days = Días

export-settings = Exportar configuración

save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = Guarda toda la configuración en un archivo .toml. Las claves guardadas permanecen en el almacenamiento de usuario de Windows.

export = Exportar

import-settings = Importar configuración

replace-the-current-settings-with-a-previously-exported-file = Sustituye la configuración actual por un archivo exportado anteriormente.

import = Importar

clear-usage-data = Borrar datos de uso

delete-the-collected-usage-history-it-is-rebuilt-from-local-provi = Borra el historial de uso recopilado. Se reconstruye a partir de los registros locales de los proveedores en el siguiente análisis.

clear = Borrar

usage-data-clear-failed = Error al borrar los datos de uso

the-background-worker-is-unavailable = El proceso en segundo plano no está disponible.

usage-data-cleared = Datos de uso borrados.

reset-all-settings = Restablecer toda la configuración

restore-every-default-and-start-the-welcome-flow-again = Restaura todos los valores predeterminados y vuelve a iniciar la bienvenida.

reset = Restablecer

backup = Copia de seguridad

data = Datos

rendering = Renderizado

software-rendering = Renderizado por software

software-rendering-description = Dibuja las ventanas con el procesador en lugar de la tarjeta gráfica. Puede ayudar cuando un juego ocupa la GPU; las animaciones pueden ser menos fluidas.

settings-exported = Configuración exportada.

settings-export-failed = Error al exportar la configuración

settings-imported = Configuración importada.

settings-import-failed = Error al importar la configuración

settings-reset-failed = Error al restablecer la configuración

reset-all-settings-bbfe66 = ¿Restablecer toda la configuración?

every-setting-returns-to-its-default-and-the-welcome-flow-opens-a = Toda la configuración vuelve a sus valores predeterminados y se abre de nuevo la bienvenida. Se conservan las claves guardadas y los datos de uso.

cancel = Cancelar

windows = Windows

light = Claro

dark = Oscuro

color-theme = Tema de color

applies-to-settings-the-popup-and-its-tray-menu = Se aplica a Configuración, a la ventana emergente y a su menú de bandeja.

accent-color = Color de acento

windows-follows-your-system-accent = Windows sigue el color de acento del sistema.


font = Fuente

any-font-installed-on-this-pc = Cualquier fuente instalada en este PC.
no-matching-fonts = No hay fuentes coincidentes

windows-default = Predeterminado de Windows




monochrome = Monocromo

time-format = Formato de hora

msg-12-hour = 12 horas

msg-24-hour = 24 horas

popup-background = Fondo de la ventana emergente
popup-theme = Tema de la ventana emergente
popup-theme-description = Solo cambia la ventana emergente. La configuración mantiene el aspecto de Windows.
popup-theme-fluent = Fluent
popup-theme-vercel = Vercel
popup-theme-built-in = Integrado
popup-theme-vscode = Tema de VS Code
vscode-themes = Temas de VS Code
vscode-themes-description = Usa temas de color de Visual Studio Code en la ventana emergente: explora Open VSX o importa un archivo de tema .vsix o .json.
import-theme = Importar tema
importing-theme = Importando…
remove-theme = Quitar tema
browse-open-vsx = Explorar Open VSX
browse-open-vsx-description = Busca e instala temas de color del registro open-vsx.org
search-color-themes = Buscar temas de color
open-vsx-search = Buscar
open-vsx-browse = Explorar
open-vsx-searching = Buscando…
no-themes-found = No se encontraron temas de color
open-vsx-load-failed = No se pudieron cargar los temas de Open VSX
open-vsx-retry = Reintentar
open-vsx-preview-loading = Cargando vista previa…
open-vsx-preview-hint = Haz clic en un tema para previsualizarlo en la ventana emergente. Instalar conserva el paquete completo; el botón de descarga de un tema conserva solo ese.
open-vsx-preview-empty = Esta extensión no incluye temas de color
open-vsx-install = Instalar
open-vsx-install-one = Instalar solo este tema
open-vsx-installed = Instalado
open-vsx-installing = Instalando…
theme-installed = Tema instalado
theme-install-failed = No se pudo instalar el tema
theme-remove-failed = No se pudo quitar el tema

acrylic = Acrílico

mica = Mica

solid = Sólido

bottom-bar-size = Tamaño de la barra inferior

comfortable = Cómodo

compact = Compacto

popup-corner-radius = Radio de las esquinas de la ventana emergente
popup-borders = Bordes
popup-borders-description = Elegir qué partes de la ventana emergente se contornean
popup-card-borders = Tarjetas y controles
popup-window-border = Borde de la ventana
popup-theme-contrast = Contraste
popup-theme-contrast-description = Resalta más o menos el texto y los contornos de los temas de VS Code
popup-theme-tint = Tinte
popup-theme-tint-description = Cuánto cubre el fondo del tema el cristal Mica o Acrylic

animation-effects = Efectos de animación

glide-transitions-in-the-popup-and-settings-windows-own-animation = Transiciones suaves en la ventana emergente y en Configuración. También se respeta la opción de animaciones de Windows.

popup = Ventana emergente

motion = Movimiento

blue = Azul

purple = Morado

pink = Rosa

red = Rojo

orange = Naranja

green = Verde

teal = Verde azulado

show-edit-button = Mostrar el botón Editar en la barra inferior
show-edit-button-description = El modo de edición muestra asas en Inicio para arrastrar los widgets a un nuevo orden. Inícialo aquí para mantener compacta la barra inferior.
start-editing = Empezar a editar

use-two-columns = Usar dos columnas

several-accounts-of-one-provider = Varias cuentas de un proveedor

separate-tabs-gives-every-instance-its-own-tab-grouped-shows-one = Pestañas separadas da una pestaña a cada instancia. Agrupado muestra una pestaña por proveedor, con un selector de cuentas o todas las cuentas apiladas.

use-monochrome-icons = Usar iconos monocromos

draw-provider-marks-in-the-popup-without-brand-colors = Mostrar los iconos de los proveedores en la ventana emergente sin los colores de marca.

show-used-instead-of-remaining = Mostrar usado en lugar de restante

show-usage-in-values-when-possible = Mostrar el uso en valores (cuando sea posible)

adds-exact-used-limit-amounts-next-to-percentages-when-a-provider = Añade los valores exactos de uso/límite junto a los porcentajes cuando el proveedor los indica.

show-usage-pace = Mostrar el ritmo de uso

marks-whether-you-re-burning-quota-faster-or-slower-than-an-even = Indica si consumes la cuota más rápido o más despacio que un ritmo uniforme.



show-account-name = Mostrar el nombre de la cuenta

show-on-home-tab = Mostrar en la pestaña Inicio

layout = Diseño

donut = Anillo

cards = Tarjetas

tabs = Pestañas
enable-active-threads = Seguir los hilos activos
active-threads-description = Mientras el panel esté abierto, muestra la actividad de los proveedores incluidos en las estadísticas de uso.
show-active-threads-tab = Mostrar en la barra inferior
active-threads-tab-description = También puedes abrir la lista pulsando el indicador de actividad del proveedor.
hide-empty-threads-tab = Ocultar la pestaña cuando no haya hilos activos
active-threads-tab-disabled = Primero activa la pestaña en la barra inferior.
active-threads-disabled = Primero activa el seguimiento de hilos.

usage-widget = Widget de uso

card = Tarjeta

tab = Pestaña

popup-cards = Tarjetas de la ventana emergente

choose-which-cards-this-account-shows-on-home-and-on-its-own-tab = Elige las tarjetas que esta cuenta muestra en Inicio y en su propia pestaña.

choose-which-cards-this-account-shows-on-its-own-tab-turn-on-show = Elige las tarjetas que esta cuenta muestra en su propia pestaña. Activa Mostrar en Inicio para elegir las tarjetas de Inicio.

msg-30-seconds = 30 segundos

msg-1-minute = 1 minuto

msg-2-minutes = 2 minutos

msg-5-minutes = 5 minutos

msg-10-minutes = 10 minutos

msg-15-minutes = 15 minutos

msg-30-minutes = 30 minutos

msg-45-minutes = 45 minutos

msg-60-minutes = 60 minutos

start-with-windows = Iniciar con Windows

open-codex-minibar-in-the-tray-when-you-sign-in = Abrir Codex Minibar en la bandeja al iniciar sesión.

refresh-interval = Intervalo de actualización

how-often-this-instance-s-quotas-are-read = Frecuencia con la que se leen las cuotas de esta instancia. Los intervalos más largos evitan los límites de solicitudes del proveedor.

enable-usage-stats = Activar estadísticas de uso

scan-local-provider-history-for-the-usage-tab-and-cost-totals = Analizar el historial local de los proveedores para la pestaña Uso y los costes totales.

collection-period = Intervalo de recopilación

how-often-local-provider-history-is-scanned = Frecuencia con la que se analiza el historial local de los proveedores.

check-for-confirmed-tibo-resets = Buscar restablecimientos confirmados de Tibo

reads-the-app-s-public-github-feed-and-keeps-the-latest-announcem = Lee el canal público de la aplicación en GitHub y guarda el último anuncio en caché.

notify-when-new-reset-info-arrives = Notificar cuando haya nueva información de restablecimiento

shows-a-notification-when-the-feed-reports-a-possible-reset-never = Muestra una notificación cuando el canal informa de un posible restablecimiento, nunca a la hora del restablecimiento.

check-every = Comprobar cada

the-feed-is-also-checked-immediately-when-the-app-starts-or-this = El canal también se comprueba inmediatamente al iniciar la aplicación o activar esta opción.

msg-1-hour = 1 hora

msg-3-hours = 3 horas

msg-2-hours = 2 horas

msg-5-hours = 5 horas

msg-6-hours = 6 horas

msg-12-hours = 12 horas

msg-24-hours = 24 horas

tibo-resets = Tibo Resets™

enable-a-provider-in-the-providers-tab-to-include-it-here = Activa un proveedor en la pestaña Proveedores para incluirlo aquí.

add-a-management-key = Añadir clave de administración

usage-statistics-are-off-on-this-provider-s-page = Las estadísticas de uso están desactivadas en la página de este proveedor

included-providers = Proveedores incluidos

choose-which-accounts-count-toward-this-machine-s-usage-tab-and-h = Elige las cuentas incluidas en la pestaña Uso y en el total de Inicio de este equipo. Las cuentas excluidas siguen recopilando datos y muestran el uso en su propia página.

download-the-latest-stream-deck-companion-from-github-and-open-it = Descarga el complemento más reciente de Stream Deck desde GitHub y abre el instalador.

downloading-the-latest-stream-deck-companion-from-github = Descargando el complemento más reciente de Stream Deck desde GitHub…

opening-the-stream-deck-installer = Abriendo el instalador de Stream Deck…

the-installer-is-open-finish-the-installation-in-stream-deck = El instalador está abierto. Completa la instalación en Stream Deck.

the-plugin-could-not-be-downloaded-or-opened-try-again = No se pudo descargar o abrir el plugin. Inténtalo de nuevo.

downloading = Descargando…

opening = Abriendo…

install-plugin = Instalar plugin

stream-deck-companion = Complemento de Stream Deck

check-your-connection-then-try-again = Comprueba tu conexión e inténtalo de nuevo.

on = Activado

off = Desactivado

more-options = Más opciones

custom-color = Color personalizado

run-troubleshoot-with-ai = Ejecutar diagnóstico con IA

let-an-installed-ai-cli-read-the-log-and-investigate-a-problem = Permite que una CLI de IA instalada lea el registro e investigue un problema.

choose-tool = Elegir herramienta

application-log = Registro de la aplicación

log-txt-in-the-app-data-folder = log.txt en la carpeta de datos de la aplicación.

open-log-txt = Abrir log.txt

could-not-open-log-txt = No se pudo abrir log.txt

open-logs-folder = Abrir carpeta de registros

could-not-open-logs-folder = No se pudo abrir la carpeta de registros

no-log-events-yet = Aún no hay eventos en el registro.

live-tail = Seguimiento en directo

no-supported-ai-tool-found = No se encontró ninguna herramienta de IA compatible

install-codex-or-claude-code-and-make-it-available-to-minibar = Instala Codex o Claude Code y haz que esté disponible para Minibar.

general = General

appearance = Apariencia

providers = Proveedores

customize = Personalizar

limit-activation = Activación de límites

tray = Bandeja

notifications = Notificaciones

advanced = Avanzado

log = Registro

integrations = Integraciones

about-updates = Acerca de y actualizaciones

successful-activations = Activaciones correctas

failed-activations = Activaciones fallidas

when-limits-reset = Cuando se restablezcan los límites

when-5-hour-remaining-hits = Cuando el restante de 5 horas llegue al { $v0 }%

when-weekly-remaining-hits = Cuando el restante semanal llegue al { $v0 }%

low-usage = Poca cuota restante

shows-a-notification-once-per-window-when-the-remaining-share-dro = Muestra una notificación una vez por ventana cuando la proporción restante baja hasta el umbral.

threshold = Umbral

found-in-opencode-auth-or-local-history = Encontrado en la autenticación o en el historial local de OpenCode.

not-found-turn-it-on-if-it-s-set-up-elsewhere = No encontrado. Actívalo si está configurado en otro lugar.

account-credentials-are-already-set = Las credenciales de la cuenta ya están configuradas.

optional-add-accounts-later-in-providers = Opcional. Añade cuentas más adelante en Proveedores.

found-an-official-agy-sign-in-on-this-pc = Se encontró un inicio de sesión oficial de agy en este PC.

not-found-sign-in-with-agy-before-enabling-it = No encontrado. Inicia sesión con agy antes de activarlo.

found-an-official-grok-cli-sign-in-on-this-pc = Se encontró un inicio de sesión oficial de Grok CLI en este PC.

not-found-run-grok-login-before-enabling-it = No encontrado. Ejecuta grok login antes de activarlo.

# src/ui/settings_window/onboarding.rs
found-an-official-command-code-cli-sign-in-on-this-pc = Se encontró un inicio de sesión oficial de Command Code CLI en este PC.

# src/ui/settings_window/onboarding.rs
not-found-run-cmdc-login-before-enabling-it = No encontrado. Ejecuta cmdc login antes de activarlo.

found-kiro-ide-kiro-crew-or-a-signed-in-kiro-cli = Se encontró Kiro IDE, Kiro Crew o una Kiro CLI con sesión iniciada.

not-found-install-kiro-ide-or-kiro-crew-or-sign-in-to-kiro-cli = No encontrado. Instala Kiro IDE o Kiro Crew, o inicia sesión en Kiro CLI.

found-on-this-pc = Encontrado en este PC.

not-found-turn-it-on-if-it-s-installed-somewhere-else = No encontrado. Actívalo si está instalado en otro lugar.

setup-could-not-be-saved = No se pudo guardar la configuración inicial

detected = Detectado

starts-a-new-codex-or-claude-session-as-soon-as-a-window-is-avail = Inicia una nueva sesión de Codex, Claude o Antigravity (Gemini) en cuanto hay una ventana disponible, sin esperar tu primera solicitud.

collect-usage-data = Recopilar datos de uso

scans-local-provider-history-for-usage-stats = Analiza el historial local de los proveedores para las estadísticas de uso.

startup = Inicio automático

features = Funciones

customization = Personalización

when-a-new-version-is-found = Cuando se encuentre una nueva versión

activity = Actividad

choose-providers = Elegir proveedores
choose-a-theme = Elegir un tema
theme-step-description = Elige los colores de Configuración y de la ventana emergente. La ventana emergente muestra cada cambio al instante.

we-turned-on-the-providers-found-on-this-pc-you-can-change-this-l = Hemos activado los proveedores encontrados en este PC. Puedes cambiarlo más adelante.

general-settings = Configuración general

you-can-change-these-later-in-settings = Puedes cambiarlo más adelante en Configuración.

turn-off-anything-you-don-t-want-to-hear-about-you-can-change-the = Desactiva las notificaciones que no quieras recibir. Puedes cambiarlas más adelante en Configuración.

back = Atrás

continue = Continuar

done = Finalizar

details = Detalles

added = Añadido

reads-the-session-and-weekly-limits-of-a-claude-subscription-with = Lee los límites de sesión y semanales de una suscripción de Claude sin iniciar sesión en Claude Code.

msg-1-open-claude-in-a-separate-browser-profile-or-private-window-sig = 1. Abre Claude en un perfil de navegador separado o en una ventana privada. Inicia sesión en la cuenta que quieras seguir y confirma su correo en la configuración de Claude.

open-claude-ai = Abrir claude.ai

msg-2-in-chrome-or-edge-press-f12-open-application-storage-cookies-an = 2. En Chrome o Edge, pulsa F12. Abre Application > Storage > Cookies y selecciona https://claude.ai.

msg-3-find-sessionkey-copy-its-value-not-its-name-or-the-whole-cookie = 3. Busca sessionKey. Copia su campo Value, no su nombre ni toda la tabla de cookies, y pégalo en el campo de arriba.

how-to-view-cookies-in-chrome = Cómo ver las cookies en Chrome

a-cookie-header-containing-sessionkey-also-works-when-the-session = También sirve un encabezado Cookie que contenga sessionKey. Cuando caduque la sesión, pega uno nuevo aquí.

use-the-access-token-from-a-claude-code-subscription-login-miniba = Usa el token de acceso de un inicio de sesión de suscripción de Claude Code. Minibar no puede renovar un token pegado; usa Origen: Carpeta de configuración cuando sea posible.

copy-only-claudeaioauth-accesstoken-starts-with-sk-ant-oat-from-t = Copia solo claudeAiOauth.accessToken (empieza por sk-ant-oat) del archivo .credentials.json de ese inicio de sesión, sin comillas. No uses claude setup-token: puede carecer de acceso al uso.

claude-code-log-in-with-multiple-accounts = Claude Code: iniciar sesión con varias cuentas

requires-a-claude-subscription-login-with-usage-access-api-keys-a = Requiere un inicio de sesión de suscripción de Claude con acceso al uso. Las claves de API y de Admin API no muestran los límites de la suscripción.

this-provider = este proveedor

track-another-account-or-a-provider-minibar-has-not-shown-yet = Sigue otra cuenta o un proveedor que Minibar aún no haya mostrado.

e-g-work = p. ej., Trabajo

name = Nombre

shown-on-its-tab-home-card-tray-and-notifications = Se muestra en su pestaña, tarjeta de Inicio, bandeja y notificaciones.

badge = Distintivo

auto = Automático

badge-color = Color del distintivo

up-to-three-letters-empty-uses-the-name-s-initials-badges-show-wh = Hasta tres letras; si está vacío, se usan las iniciales del nombre. Los distintivos aparecen cuando hay más de una instancia del proveedor activada.

add-provider = Añadir proveedor

next = Siguiente

minibar-stops-reading-name-and-forgets-its-saved-keys-schedules-t = Minibar deja de leer { $name } y olvida sus claves guardadas, programaciones, indicadores de bandeja y posición en Inicio.{ $v0 }

its-config-folder-stays-on-disk = { " " }Su carpeta de configuración permanece en el disco.

delete-name = ¿Eliminar { $name }?

delete = Eliminar

finish-signing-in-in-your-browser-cancel-stops-this-login = Completa el inicio de sesión en el navegador. Cancelar detiene este inicio de sesión.

runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = Ejecuta el inicio de sesión de Claude Code para { $name }, usando su carpeta de configuración como CLAUDE_CONFIG_DIR. El inicio de sesión permanece en esa carpeta, donde Claude Code lo mantiene actualizado. Requiere Claude Code nativo para Windows.

runs-codex-s-own-login-for-name-with-its-config-folder-as-codex-h = Ejecuta el inicio de sesión de Codex para { $name }, usando su carpeta de configuración como CODEX_HOME. El inicio de sesión permanece en esa carpeta, donde Codex lo mantiene actualizado. Requiere la CLI o la aplicación de escritorio nativa de Codex.

sign-in-to-name = Iniciar sesión en { $name }

sign-in = Iniciar sesión

for = Para { $v0 }.

browser-session = Sesión del navegador

oauth-token = Token OAuth

session-key = Clave de sesión

paste-the-sessionkey-value = Pega el valor de sessionKey

oauth-access-token = Token de acceso OAuth

the-saved-credential-is-replaced-only-after-the-new-one-passes-th = La credencial guardada solo se sustituye cuando la nueva supera la comprobación.

claude-credential = Credencial de Claude

check-and-save = Comprobar y guardar

key-name-optional = Nombre de la clave (opcional)

e-g-personal = p. ej., Personal

leave-blank-to-use-the-name-from-openrouter = Déjalo vacío para usar el nombre de OpenRouter.

minibar-checks-the-key-with-openrouter-before-saving-it = Minibar comprueba la clave con OpenRouter antes de guardarla.

replace-api-key = Sustituir clave de API

add-api-key = Añadir clave de API

management-key = Clave de administración

create-one-under-settings-management-keys-on-openrouter-ai = Crea una en Settings → Management keys en openrouter.ai.

replace-management-key = Sustituir clave de administración

add-management-key = Añadir clave de administración

key-name = Nombre de la clave

rename-key = Renombrar clave

save = Guardar

this-key = esta clave

minibar-stops-tracking-hint-the-key-keeps-working-on-openrouter = Minibar deja de seguir { $hint }. La clave sigue funcionando en OpenRouter.

remove-api-key = ¿Eliminar clave de API?

remove = Eliminar

minibar-stops-showing-credit-balance-and-usage-history-for-the-ke = Minibar deja de mostrar el saldo de créditos y el historial de uso de { $v0 }. La clave sigue funcionando en OpenRouter.

remove-management-key = ¿Eliminar clave de administración?

saved-in-windows-user-storage-never-in-the-settings-file = Guardada en el almacenamiento de usuario de Windows, nunca en el archivo de configuración.

save-key = Guardar clave

minibar-forgets-the-saved-key-of-it-keeps-working-with-opencode = Minibar olvida la clave guardada de { $v0 }. Sigue funcionando con OpenCode.

signing-in = Iniciando sesión…

checking = Comprobando…

choose-a-provider = Elige un proveedor.

reason-it-is-already-in-the-list = { $reason }. Ya está en la lista.

added-name = Se añadió { $name }.

could-not-add-the-provider-error = No se pudo añadir el proveedor: { $error }

this-provider-no-longer-exists = Este proveedor ya no existe.

could-not-delete-the-provider-error = No se pudo eliminar el proveedor: { $error }

paste-a-credential-first = Primero pega una credencial.

credential-saved-in-windows-user-storage = Credencial guardada en el almacenamiento de usuario de Windows.

paste-a-key-first = Primero pega una clave.

this-account-no-longer-exists = Esta cuenta ya no existe.

api-key-saved-in-windows-user-storage = Clave de API guardada en el almacenamiento de usuario de Windows.

management-key-replaced = Clave de administración sustituida.

management-key-added = Clave de administración añadida.

could-not-rename-the-key-error = No se pudo renombrar la clave: { $error }

api-key-renamed = Clave de API renombrada.

could-not-remove-the-key-error = No se pudo eliminar la clave: { $error }

api-key-removed = Clave de API eliminada.

management-key-removed = Clave de administración eliminada.

could-not-save-the-key-error = No se pudo guardar la clave: { $error }

api-key-saved = Clave de API guardada.

switch-source-to-config-folder-to-sign-in = Cambia Origen a Carpeta de configuración para iniciar sesión.

this-provider-has-no-config-folder = Este proveedor no tiene carpeta de configuración.

another-instance-already-reads-this-config-folder-choose-a-differ = Otra instancia ya lee esta carpeta de configuración. Primero elige otra carpeta.

this-provider-has-no-sign-in = Este proveedor no tiene inicio de sesión.

signed-in-its-cli-keeps-the-login-fresh-in-its-config-folder = Se inició sesión en { $v0 }. Su CLI mantiene el inicio de sesión actualizado en su carpeta de configuración.

no-keys-yet = Aún no hay claves

management-key-5c8cf2 = { " " }· clave de administración

using-a-saved-credential = Usando una credencial guardada

paste-a-credential-under-account = Pega una credencial en Cuenta

needs-an-api-key-or-opencode-sign-in = Requiere una clave de API o iniciar sesión en OpenCode

needs-an-api-key = Requiere una clave de API

not-found-set-its-folder-under-runtime = No encontrado. Configura su carpeta en Entorno de ejecución.

using-a-saved-api-key = Usando una clave de API guardada

using-opencode-sign-in-or-local-history = Usando el inicio de sesión de OpenCode o el historial local

reading-cli = Leyendo { $cli }

reading-crew = Leyendo { $crew }

reading-app = Leyendo { $app }

checking-kiro-ide-kiro-crew-and-cli = Comprobando Kiro IDE, Kiro Crew y CLI…

checking-installed-app-and-cli = Comprobando la aplicación y la CLI instaladas…

checking-cli = Comprobando CLI…

checking-installed-app = Comprobando la aplicación instalada…

no-providers-yet-add-one-to-start-reading-limits = Aún no hay proveedores. Añade uno para empezar a leer los límites.

is-off-so-it-doesn-t-appear-in-the-minibar-or-tray-turn-it-on-to = { $v0 } está desactivado y no aparece en el minibar ni en la bandeja. Actívalo para empezar a leer el uso.

replace-chatgpt-logo-with-codex = Sustituir el logo de ChatGPT por el de Codex
use-cursor-name = Mostrar Cursor en lugar de Grok Build
show-fable-inside-the-weekly-bar = Mostrar Fable dentro de la barra semanal
draws-the-fable-only-limit-as-a-colored-segment-of-the-weekly-bar = Muestra el límite exclusivo de Fable como un segmento de color de la barra semanal en lugar de una tarjeta aparte.

limits-only = Solo límites

delete-provider = Eliminar proveedor

display-name = Nombre para mostrar

shown-on-popup-tabs-home-cards-the-tray-and-notifications = Se muestra en las pestañas emergentes, tarjetas de Inicio, bandeja y notificaciones.

up-to-three-letters-leave-empty-to-use-the-name-s-initials-shown = Hasta tres letras. Déjalo vacío para usar las iniciales del nombre. Se muestra cuando hay más de una instancia del proveedor activada.

auto-uses-a-neutral-plate-that-follows-the-theme = Automático usa un fondo neutro que sigue el tema.

show-on-home = Mostrar en Inicio

its-provider-tab-stays-available-when-hidden-from-home = La pestaña del proveedor sigue disponible cuando se oculta de Inicio.

credential = Credencial

signed-in-as-identity = Sesión iniciada como { $identity }

saved-in-windows-user-storage = Guardada en el almacenamiento de usuario de Windows

paste-a-sessionkey-or-an-oauth-access-token = Pega una sessionKey o un token de acceso OAuth.

reads-limits-only-minibar-cannot-refresh-a-pasted-credential = Solo lee los límites. Minibar no puede renovar una credencial pegada.

replace-credential = Sustituir credencial

add-credential = Añadir credencial

signed-in-account = Cuenta con sesión iniciada

not-signed-in-yet-or-no-limits-read-so-far = Aún no se ha iniciado sesión o no se han leído límites.

account = Cuenta

runtime = Entorno de ejecución

minibar-finds-these-automatically = { $v0 } Minibar encuentra estos elementos automáticamente.

in-use = En uso

found = Encontrado

copy-path = Copiar ruta

open-folder = Abrir carpeta

path-copied = Ruta copiada.

not-installed-or-installed-somewhere-minibar-doesn-t-look = No instalado, o instalado en un lugar que Minibar no comprueba.

not-found = No encontrado

choose-folder = Elegir carpeta…

select-folder = Seleccionar carpeta

choose-folder-1838a4 = Elegir carpeta

only-needed-if-automatic-detection-misses-your-install = Solo es necesario si la detección automática no encuentra la instalación.

source = Origen

config-folder-reads-the-claude-code-login-in-claude-config-dir-ma = Carpeta de configuración lee el inicio de sesión de Claude Code en CLAUDE_CONFIG_DIR. Credencial manual solo lee los límites de una credencial pegada.

config-folder = Carpeta de configuración

manual = Manual

passed-to-the-cli-as-env-leave-empty-to-use = Se pasa a la CLI como { $env }. Déjalo vacío para usar { $v0 }.

the-standard-folder = la carpeta predeterminada

a-folder-minibar-creates-for-this-instance = una carpeta que Minibar crea para esta instancia

other-already-reads-this-folder-two-instances-must-not-share-a-lo = { $other } ya lee esta carpeta. Dos instancias no deben compartir un inicio de sesión, o el uso se contará dos veces.

automatic-activation = Activación automática

starts-this-account-s-5-hour-window-when-it-resets-using-its-own = Inicia la ventana de 5 horas de esta cuenta cuando se restablece, usando su propio inicio de sesión. Las programaciones y pausas están en Activación de límites.

usage-statistics = Estadísticas de uso

scans-this-instance-s-local-history-for-its-usage-card-turn-off-t = Analiza el historial local de esta instancia para su tarjeta de uso. Desactívalo para detener toda la recopilación.

opencode-sign-in-or-local-history = Inicio de sesión de OpenCode o historial local

found-in-opencode-auth-environment-a-saved-key-or-local-history = Encontrado en la autenticación de OpenCode, el entorno, una clave guardada o el historial local.

nothing-found-in-opencode-auth-environment-or-local-history = No se encontró nada en la autenticación de OpenCode, el entorno ni el historial local.

replace-key = Sustituir clave

optional-only-needed-without-opencode-sign-in-on-this-pc = Opcional. Solo es necesario si no has iniciado sesión en OpenCode en este PC.

add-the-key-of-the-account-this-instance-tracks = Añade la clave de la cuenta que sigue esta instancia.

keys = Claves

a-management-key-shows-credit-balance-and-usage-history-api-keys = Una clave de administración muestra el saldo de créditos y el historial de uso. Las claves de API muestran el gasto por clave.

could-not-read-the-saved-key-reopen-this-page-to-retry = No se pudo leer la clave guardada. Vuelve a abrir esta página para reintentar.

credit-balance-and-account-wide-usage-history = Saldo de créditos e historial de uso de toda la cuenta

not-added-add-one-to-see-credit-balance-and-usage-history = No añadida. Añade una para ver el saldo de créditos y el historial de uso.

last-updated = Última actualización { $v0 }, { $v1 }

no-api-keys-yet-add-one-to-track-spend-per-key = Aún no hay claves de API. Añade una para seguir el gasto por clave.

key = Clave

spend = Gasto

limit = Límite

error-reopen-this-page-to-retry = { $error }. Vuelve a abrir esta página para reintentar.

could-not-read-key = No se pudo leer la clave

not-saved = No guardada

unnamed = Sin nombre

of-the-limit = { $v0 } del límite de { $v1 }

no-spend-limit-key-spend-account-credits-purchased = Sin límite de gasto. Gasto de la clave: { $v0 }. Créditos comprados de la cuenta: { $v1 }.

none = Ninguno

add-key = Añadir clave

openrouter-account-credentials-are-configured = Las credenciales de la cuenta de OpenRouter están configuradas

saved-api-key = Clave de API guardada

saved-credential = Credencial guardada

opencode-auth-json-or-local-database = auth.json o base de datos local de OpenCode

that-doesn-t-look-like-an-openrouter-key-keys-start-with-sk-or = Eso no parece una clave de OpenRouter. Las claves empiezan por sk-or-.

codex-cli-folder = Carpeta de Codex CLI

claude-code-cli-folder = Carpeta de Claude Code CLI

cursor-app-folder = Carpeta de la aplicación Cursor
grok-build-app-folder = Carpeta de la aplicación Grok Build

grok-cli-folder = Carpeta de Grok CLI

command-code-cli-folder = Carpeta de Command Code CLI

kiro-ide-folder = Carpeta de Kiro IDE

kiro-crew-app-path = Ruta de la aplicación Kiro Crew

kiro-cli-folder = Carpeta de Kiro CLI

reads-the-signed-in-codex-cli-or-desktop-app = Lee la CLI o la aplicación de escritorio de Codex con sesión iniciada.

reads-your-existing-claude-code-login = Lee tu inicio de sesión actual de Claude Code.

reads-the-signed-in-cursor-app-for-this-billing-cycle = Lee la aplicación Cursor con sesión iniciada para este ciclo de facturación.
grok-build-billing-description = Lee la aplicación Grok Build con sesión iniciada para este ciclo de facturación.

reads-zen-auth-and-local-opencode-history = Lee la autenticación de Zen y el historial local de OpenCode.

reads-go-quota-windows-and-local-opencode-history = Lee las ventanas de cuota de Go y el historial local de OpenCode.

reads-api-key-usage-and-spend-limits-a-management-key-also-enable = Lee el uso de las claves de API y los límites de gasto. Una clave de administración también permite ver el historial de uso y el saldo de créditos.

reads-subscription-quota-from-your-existing-official-agy-windows = Lee la cuota de suscripción desde tu inicio de sesión oficial actual de agy en Windows.

reads-supergrok-subscription-credits-from-your-existing-official = Lee los créditos de la suscripción SuperGrok desde tu inicio de sesión oficial actual de Grok CLI.

reads-command-code-5h-weekly-and-monthly-credits-from-your-existin = Lee los créditos de 5 horas, semanales y mensuales de Command Code desde tu inicio de sesión oficial actual de la CLI.

fetches-kiro-s-live-monthly-credits-with-its-shared-sign-in-recog = Obtiene los créditos mensuales actuales de Kiro con su inicio de sesión compartido; reconoce instalaciones de IDE, Crew y CLI.

codex-desktop-app = Aplicación de escritorio de Codex

codex-cli = Codex CLI

claude-desktop-app = Aplicación de escritorio de Claude

claude-code-cli = Claude Code CLI

cursor-app = Aplicación Cursor
grok-build-app = Aplicación Grok Build

antigravity-app = Aplicación Antigravity
antigravity-profile-folder = Carpeta del perfil de Antigravity
antigravity-default-profile = Déjalo vacío para usar el inicio de sesión predeterminado de agy, o selecciona el GEMINI_HOME de un perfil con sesión iniciada.
antigravity-isolated-profile = Selecciona un perfil de T3 Code con sesión iniciada, o define GEMINI_HOME con esta carpeta y ejecuta agy acp --login en modo SSH.
antigravity-renewal-failed = La sesión de este perfil de Antigravity caducó y agy no pudo renovarla; abre esta cuenta en T3 Code o ejecuta agy acp con este perfil

grok-cli = Grok CLI

command-code-cli = Command Code CLI

kiro-ide = Kiro IDE

kiro-crew = Kiro Crew

kiro-cli = Kiro CLI

supports-one-instance = { $v0 } admite una instancia

numbers = Números

progress-bars = Barras de progreso

rings = Anillos

reset-time = Hora de restablecimiento

countdown = Cuenta atrás

status = Estado

fixed = Fijo

app-accent = Color de acento de la aplicación

percentages-as-digits = Porcentajes como números

one-bar-per-indicator = Una barra por indicador

nested-rings-one-per-indicator = Anillos concéntricos, uno por indicador

when-the-limit-resets = Cuándo se restablece el límite

time-left-until-the-reset = Tiempo restante hasta el restablecimiento

used = Usado

remaining = Restante

app-icon = Icono de la aplicación

widget = Widget { $v0 }

the-codex-minibar-icon = El icono de Codex Minibar

style-no-indicators = { $style } · Sin indicadores

widget-removed = Widget eliminado

undo = Deshacer

tray-icon = Icono de bandeja

shows-the-app-icon = Muestra el icono de la aplicación.

add-widget = Añadir widget

add-app-icon = Añadir icono de la aplicación

move-up = Subir

move-down = Bajar

edit = Editar

duplicate = Duplicar

shows-the-codex-minibar-icon-in-the-notification-area-it-has-no-i = Muestra el icono de Codex Minibar en el área de notificación. No tiene indicadores que configurar.

style = Estilo

up-to-max-indicators-quotas-drawn-in-this-order-expand-one-to-cha = Hasta { $max_indicators } cuotas, dibujadas en este orden. Expande una para cambiarla.

indicators = Indicadores

remove-widget = Eliminar widget

add-indicator = Añadir indicador

unsupported = No compatible: { $v0 }

remove-indicator = Eliminar indicador

unsupported-bba2a8 = No compatible ({ $v0 })

unavailable-0c5d75 = No disponible ({ $v0 })

metric = Métrica

show = Mostrar

color = Color

fixed-color = Color fijo

troubleshooting-could-not-start = No se pudo iniciar el diagnóstico

choose-which-installed-ai-tool-should-investigate-the-problem = Elige qué herramienta de IA instalada debe investigar el problema.

open-terminal = Abrir terminal

version-is-available = { $version } disponible

update-now = Actualizar ahora

missing-a-provider = ¿Falta un proveedor?

ask-for-it-or-build-it-yourself = Solicítalo o créalo tú mismo.

request-a-provider = Solicitar un proveedor

contribute-one = Contribuir con uno

disabled = Desactivado

update-complete = Actualización completada

now-running-version = Ahora se ejecuta { $version }.

past-24h = Últimas 24h

language = Idioma

applies-immediately-to-every-app-window-and-notification-auto-fol = Se aplica inmediatamente a todas las ventanas y notificaciones de la aplicación. Automático sigue el idioma de pantalla de Windows.

auto-windows = Automático (Windows)

codex-minibar-settings = Configuración de Codex Minibar

welcome-to-codex-minibar = Bienvenido a Codex Minibar

exit = Salir

update-available-67fd3a = Actualización disponible

name-weekly = { $name } semanal

tokens-94e0b9 = { $v0 }: { $v1 } tokens

requests-priced = { $v0 ->
    [one] { $v0 } solicitud · { $v1 } con precio
   *[other] { $v0 } solicitudes · { $v1 } con precio
    }

requests = { $v0 ->
    [one] { $v0 } solicitud
   *[other] { $v0 } solicitudes
    }

credits-338f52 = CRÉDITOS

cloud-session-credits = CRÉDITOS DE SESIÓN EN LA NUBE

name-login-expires-in-days-left = { $days_left ->
    [one] El inicio de sesión de { $name } caduca en { $days_left } día
   *[other] El inicio de sesión de { $name } caduca en { $days_left } días
    }

name-error = Error de { $name }

sessions = { $v0 ->
    [one] { $v0 } sesión
   *[other] { $v0 } sesiones
    }

api-estimate = Estimación de API

start-to-end = { $start } a { $end }

to = { $v0 } a { $v1 }

share-1-of-other = { $share }% de { $v0 } · { $other }

excluded-other = Excluido · { $other }

exclude-from-usage-stats = Haz clic para excluir de las estadísticas

include-in-usage-stats = Haz clic para incluir en las estadísticas

cost-885dc4 = coste

tokens-339143 = tokens

sessions-0e5e29 = { $v0 ->
    [one] · { $v0 } sesión
   *[other] · { $v0 } sesiones
    }

api-key = Clave de API

api-keys = Claves de API

name-deleted = Se eliminó { $name }.

openrouter-api-key-no-longer-exists = La clave de API de OpenRouter ya no existe

openrouter-account-no-longer-exists = La cuenta de OpenRouter ya no existe

credit = { $v0 } crédito

agy-cli-folder = Carpeta de agy CLI

folder-with-codex-exe-codex-cmd-or-codex-ps1-leave-empty-to-find = Carpeta con codex.exe, codex.cmd o codex.ps1. Déjalo vacío para encontrarla automáticamente.

folder-with-claude-exe-claude-cmd-or-claude-ps1-leave-empty-to-fi = Carpeta con claude.exe, claude.cmd o claude.ps1. Déjalo vacío para encontrarla automáticamente.

folder-with-cursor-exe-leave-empty-to-find-it-automatically-usage = Carpeta con Cursor.exe. Déjalo vacío para encontrarla automáticamente. El uso sigue procediendo del perfil con sesión iniciada.

folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = Carpeta con agy.exe, agy.cmd o agy.ps1. Déjalo vacío para encontrarla automáticamente.

folder-with-grok-exe-grok-cmd-or-grok-ps1-leave-empty-to-find-it = Carpeta con grok.exe, grok.cmd o grok.ps1. Déjalo vacío para encontrarla automáticamente.

folder-with-cmdc-cmd-or-cmdc-ps1-leave-empty-to-find-it-automati = Carpeta con cmdc.cmd o cmdc.ps1. Déjalo vacío para encontrarla automáticamente.

folder-containing-kiro-exe-or-the-executable-itself-leave-empty-t = Carpeta con Kiro.exe o el propio ejecutable. Déjalo vacío para encontrarlo automáticamente.

folder-containing-kirocrew-exe-or-the-executable-itself-leave-emp = Carpeta con KiroCrew.exe o el propio ejecutable. Déjalo vacío para detectar automáticamente instalaciones para un usuario o todos los usuarios.

folder-containing-kiro-cli-exe-or-the-executable-itself-leave-emp = Carpeta con kiro-cli.exe o el propio ejecutable. Déjalo vacío para encontrarlo automáticamente.

off-45080e = { $v0 } (desactivado)

each-widget-is-one-icon-in-the-notification-area-indicators-show = Cada widget es un icono en el área de notificación. Los indicadores muestran la cuota de un proveedor como números, barras, anillos o reloj de restablecimiento.

a-reset-clock-follows-one-quota = Un reloj de restablecimiento sigue una cuota.

ai-tool = Herramienta de IA

msg-7-days = 7 días

msg-30-days = 30 días

msg-90-days = 90 días

yellow = Amarillo

custom = Personalizado

not-available-for-manual-credentials-switch-source-to-config-fold = No disponible para credenciales manuales. Cambia Origen a Carpeta de configuración.

opencode-s-local-history-is-tracked-by-the-first-opencode-instanc = La primera instancia de OpenCode sigue su historial local.

this-provider-has-no-local-usage-history = Este proveedor no tiene historial local de uso.

this-provider-has-no-session-window-to-start = Este proveedor no tiene una ventana de sesión que iniciar.

this-provider-does-not-use-a-config-folder = Este proveedor no usa una carpeta de configuración.

could-not-save-provider-settings-error-restoring-its-previous-cre = No se pudo guardar la configuración del proveedor ({ $error }); también falló la restauración de su credencial anterior ({ $rollback_error }).

api-key-count = { $v0 ->
    [one] { $v0 } clave de API
   *[other] { $v0 } claves de API
    }

widen-home-and-usage-drag-home-blocks-between-columns-provider-ta = Amplía Inicio y Uso. Arrastra bloques de Inicio entre columnas; las pestañas de proveedores siguen compactas.

a-possible-codex-reset-is-scheduled-for-when-in-countdown = Hay un posible restablecimiento de Codex previsto para { $when } (en { $countdown })

label-possible-reset-on-when-in-countdown = { $label }: posible restablecimiento el { $when } (en { $countdown })

new-codex-reset-info = Nueva información de restablecimiento de Codex

login-expires-soon = El inicio de sesión de { $v0 } caduca pronto

it-stops-renewing-on-open-minibar-and-choose-sign-in-again = Deja de renovarse el { $v0 }. Abre Minibar y elige Volver a iniciar sesión.

could-not-clear-usage-data-error = No se pudieron borrar los datos de uso: { $error }

succeeded-at = { $v0 } se completó a las { $v1 }

failed-at-error = { $v0 } falló a las { $v1 }: { $error }

key-39df89 = Clave { $v0 }

expired = Caducado

jan = ene

feb = feb

mar = mar

apr = abr

may = may

jun = jun

jul = jul

aug = ago

sep = sep

oct = oct

nov = nov

dec = dic

quota-percent-used = { $value }% usado

quota-percent-left = { $value }% restante
quota-all = Todos
quota-word-left = restante
quota-word-used = usado

cloud-amount-used = { $amount } de { $limit } usados

cloud-amount-left = { $amount } de { $limit } restantes

range-24h = 24h

range-7d = 7d

range-30d = 30d

range-90d = 90d

home-usage-title = Uso

# Activity chart grouping
split-type = Tipo

split-by-token-type = Dividir barras por tipo de token

# OpenRouter key administration
could-not-reach-openrouter = No se pudo conectar con OpenRouter
openrouter-keys-title = Claves
openrouter-keys-new = Nueva clave
openrouter-keys-new-title = Nueva clave
openrouter-keys-back = Atrás
openrouter-keys-updating = Actualizando…
openrouter-keys-loading = Cargando claves…
openrouter-keys-load-failed = No se pudieron cargar las claves
openrouter-keys-retry = Reintentar
openrouter-keys-empty = Esta cuenta aún no tiene claves.
openrouter-keys-this-app = Esta app
openrouter-keys-no-limit = Sin límite
openrouter-keys-of-limit = { $amount } de { $limit }
openrouter-keys-resets-daily = se restablece a diario
openrouter-keys-resets-weekly = se restablece cada semana
openrouter-keys-resets-monthly = se restablece cada mes
openrouter-keys-expires-on = caduca el { $date }
openrouter-keys-expired-on = caducó el { $date }
openrouter-keys-today = hoy { $amount }
openrouter-keys-usage-breakdown = Hoy { $today } · semana { $week } · mes { $month } · total { $total }
openrouter-keys-show-all = Mostrar todas las claves ({ $count })
openrouter-keys-show-fewer = Mostrar menos
openrouter-keys-spending-limit = Límite de gasto
openrouter-keys-limit-hint = Déjalo vacío para no tener límite.
openrouter-keys-resets = Se restablece
openrouter-keys-reset-never = Nunca
openrouter-keys-reset-daily = A diario
openrouter-keys-reset-weekly = Cada semana
openrouter-keys-reset-monthly = Cada mes
openrouter-keys-byok = Contar el uso BYOK en el límite
openrouter-keys-enabled = Activada
openrouter-keys-delete = Eliminar
openrouter-keys-delete-tracked = Minibar también dejará de seguirla.
openrouter-keys-saving = Guardando…
openrouter-keys-delete-title = ¿Eliminar «{ $name }»?
openrouter-keys-delete-message = Todo lo que siga usando esta clave dejará de funcionar de inmediato. No se puede deshacer; desactivar la clave es reversible.
openrouter-keys-keep = Conservar clave
openrouter-keys-delete-confirm = Eliminar clave
openrouter-keys-deleting = Eliminando…
openrouter-keys-name = Nombre
openrouter-keys-name-placeholder = p. ej., laptop-cursor
openrouter-keys-name-required = Escribe un nombre para la clave.
openrouter-keys-invalid-amount = Escribe un importe en dólares, como 25 o 12.50.
openrouter-keys-expires = Caduca
openrouter-keys-expires-1-hour = 1 hora
openrouter-keys-expires-1-day = 1 día
openrouter-keys-expires-7-days = 7 días
openrouter-keys-expires-30-days = 30 días
openrouter-keys-expires-90-days = 90 días
openrouter-keys-expires-180-days = 180 días
openrouter-keys-expires-1-year = 1 año
openrouter-keys-expires-never = Sin caducidad
openrouter-keys-track = Seguir esta clave en Minibar
openrouter-keys-create = Crear clave
openrouter-keys-creating = Creando…
openrouter-keys-created = Clave creada
openrouter-keys-copy = Copiar clave
openrouter-keys-copied = Copiada
openrouter-keys-done = Listo
openrouter-keys-once-title = No volverás a ver esta clave
openrouter-keys-once-message = OpenRouter muestra una clave nueva solo una vez. Cópiala ahora.
openrouter-keys-pinned = La ventana emergente permanece abierta hasta que pulses Listo.
openrouter-keys-tracking = Añadiendo la clave a Minibar…
openrouter-keys-tracked = Minibar ya sigue esta clave.
openrouter-keys-track-failed = No se pudo añadir la clave a Minibar: { $error }
openrouter-keys-no-management-key = Esta cuenta no tiene clave de administración.
openrouter-keys-management-key-rejected = OpenRouter rechazó la clave de administración. Sustitúyela en Configuración.
openrouter-keys-not-a-management-key = Esta clave no puede administrar otras claves. Usa una clave de administración.
openrouter-keys-key-not-found = Esta clave ya no existe.
openrouter-keys-untrack = Quitar de la app
openrouter-keys-untracking = Quitando…
openrouter-keys-untrack-title = ¿Dejar de seguir «{ $name }»?
openrouter-keys-untrack-message = Minibar olvida esta clave. Seguirá funcionando en OpenRouter.
openrouter-keys-tracked-here = Minibar sigue esta clave.
openrouter-keys-manage-hint = Añade una clave de administración en Configuración para crear, editar y eliminar claves.

# src/ui/settings_window/notifications.rs
notification-sounds = Sonidos de notificación

# src/ui/settings_window/notifications.rs
plays-a-short-sound-with-each-notification = Reproduce un sonido breve con cada notificación

use-reset = Usar reinicio
use-reset-short = Usar
reset-using = Aplicando…
reset-confirm-message = ¿Usar un reinicio acumulado en esta cuenta? Esto borra los límites elegibles y no se puede deshacer.
reset-confirm-selected = ¿Usar «{ $name }»? Esto borra los límites que cubre y no se puede deshacer.
reset-applied = Reinicio aplicado. Se han borrado los límites elegibles.
reset-nothing-to-reset = No hay nada que reiniciar ahora.
reset-no-credit = No quedan reinicios disponibles.
reset-already-redeemed = Este reinicio ya se ha usado.
reset-unconfirmed = No se pudo confirmar el reinicio. Reintenta para comprobar la misma solicitud.
reset-applied-refresh-failed = Reinicio aplicado, pero no se pudieron cargar los nuevos límites. Actualiza para comprobarlos.
reset-in-progress = Ya hay un reinicio en curso para esta cuenta.
reset-cooldown = Los reinicios están en espera. Inténtalo más tarde.
reset-rate-limited = Demasiadas solicitudes de reinicio. Inténtalo más tarde.
reset-sign-in-again = Vuelve a iniciar sesión en Claude para usar reinicios.
reset-cli-login-required = Usa el inicio de sesión de Claude CLI de la misma cuenta para aplicar reinicios.
reset-invalid-grant = Claude devolvió un reinicio inválido.

# src/update.rs
update-downloading = Descargando actualización

# src/update.rs
update-download-progress = { $downloaded } de { $total }

# src/update.rs
update-downloaded = { $downloaded } descargados

# src/update.rs
update-installing = Instalando actualización

# src/update.rs
update-unpacking = Descomprimiendo archivos…

# src/update.rs
update-restarting = Reiniciando Codex Minibar

# src/update.rs
update-restarting-body = La aplicación se volverá a abrir en un momento.

# src/ui/settings_window/general.rs
provider-status = Estado de los proveedores

# src/ui/settings_window/general.rs
show-provider-incidents = Mostrar incidentes de los proveedores

# src/ui/settings_window/general.rs
show-provider-incidents-description = Consulta las páginas de estado públicas de Codex, Claude y Cursor cada 5 minutos y muestra los incidentes en curso en la ventana emergente
show-provider-incidents-grok-build-description = Consulta las páginas de estado públicas de Codex, Claude y Grok Build cada 5 minutos y muestra los incidentes en curso en la ventana emergente

# src/ui/settings_window/general.rs
notify-about-new-incidents = Notificar nuevos incidentes

# src/ui/settings_window/general.rs
notify-about-new-incidents-description = Muestra una notificación cuando una página de estado informa de un nuevo incidente de un proveedor activado

# src/ui/popup_window/ui/cards.rs
open-status-page = Abrir página de estado
hide-incident = Ocultar incidencia
show-incident = Mostrar incidencia

# src/surfaces/notifications.rs
provider-incident-title = { $provider }: { $impact }

# src/ui/popup_window/ui/cards.rs
status-since = Desde { $time }

# src/providers/status.rs
status-impact-maintenance = Mantenimiento

# src/providers/status.rs
status-impact-degraded = Rendimiento degradado

# src/providers/status.rs
status-impact-partial-outage = Interrupción parcial

# src/providers/status.rs
status-impact-major-outage = Interrupción grave

# src/providers/status.rs
status-stage-investigating = Investigando

# src/providers/status.rs
status-stage-identified = Identificado

# src/providers/status.rs
status-stage-monitoring = Supervisando

# src/providers/status.rs
status-stage-in-progress = En curso

# src/ui/settings_window/notifications.rs
news-and-status = Novedades y estado

# src/update/whats_new.rs
no-summary-for-this-version = Aún no hay un resumen para esta versión. Las notas completas están en GitHub.

# src/update/whats_new.rs
couldn-t-load-what-s-new = No se pudieron cargar las novedades. Revisa la conexión o lee las notas en GitHub.

# src/update/whats_new.rs
full-release-notes = Notas completas

# src/ui/settings_window/about.rs
show-what-s-new-after-updating = Mostrar novedades al actualizar

# src/ui/settings_window/about.rs
a-short-summary-of-the-release-once-it-s-installed = Un breve resumen de la versión, tras instalarla.

# src/ui/settings_window/about.rs
view = Ver

# src/ui/settings_window/general.rs
popup-shortcut = Atajo del popup
popup-shortcut-description = Púlsalo en cualquier lugar de Windows para mostrar u ocultar el popup.
shortcut-not-set = Sin definir
press-a-shortcut = Pulsa un atajo…
popup-shortcut-recording-hint = Esc cancela. Retroceso elimina el atajo.
popup-shortcut-needs-modifier = Incluye Ctrl, Alt o Win, o usa F13–F24.
popup-shortcut-in-use = Otra aplicación ya usa este atajo. Elige otro.
clear-shortcut = Eliminar atajo
taskbar = Barra de tareas
preview = Vista previa
taskbar-page-caption = Widgets de uso en vivo dibujados dentro de la barra de tareas de Windows, junto al reloj. Siguen el tema de la barra de tareas; haz clic en uno para abrir la ventana en su proveedor.
taskbar-show-widgets = Mostrar widgets en la barra de tareas
taskbar-show-widgets-description = Dibuja los widgets de abajo dentro de la barra de tareas de Windows.
taskbar-position = Posición
taskbar-position-description = Dónde se colocan los widgets en la barra de tareas. El inicio va mejor con los iconos centrados.
taskbar-position-tray = Junto al área de notificación
taskbar-position-start = Al inicio de la barra de tareas
taskbar-widgets = Widgets
taskbar-no-widgets = Aún no hay widgets
taskbar-no-widgets-description = Añade un widget para mostrar una cuota en la barra de tareas.
taskbar-show-provider-icon = Mostrar el icono del proveedor
taskbar-style-glance = Vistazo
taskbar-style-glance-hint = El icono del proveedor junto a dos líneas de texto, como el botón del tiempo.
taskbar-style-rings-hint = Un anillo de progreso por cuota con su valor al lado.
taskbar-style-bars-hint = Barras de progreso finas junto al icono del proveedor.
taskbar-menu-open = Abrir Codex Minibar
taskbar-menu-settings = Ajustes de los widgets de la barra de tareas
taskbar-menu-hide = Ocultar los widgets de la barra de tareas
taskbar-card-left = Quedan { $value }
taskbar-card-used = { $value } usado
taskbar-card-resets = Se restablece en { $time } · { $clock }
taskbar-card-no-data = Esperando datos
short-5h = 5 h
short-7d = 7 d
taskbar-style-nested = Anillos anidados
taskbar-style-dials = Esferas
taskbar-style-meters = Medidores
taskbar-style-nested-hint = Anillos concéntricos en el espacio de uno, con los valores al lado si quieres.
taskbar-style-dials-hint = Un pequeño anillo por cuota con el número dentro.
taskbar-style-meters-hint = Columnas de nivel finas, como un indicador de batería.
taskbar-show-provider-icon-description = La marca del proveedor al inicio del widget.
taskbar-show-labels = Mostrar etiquetas
taskbar-show-labels-description = Nombres cortos como 5 h y 7 d junto a los valores.
taskbar-show-values = Mostrar porcentajes
taskbar-show-values-description = Los porcentajes de las cuotas en el widget.
taskbar-show-account-count = Mostrar cuentas disponibles
taskbar-show-account-count-description = Cuántas cuentas de un grupo aún tienen cuota disponible (por ejemplo, 2/3).
taskbar-show-pace = Mostrar ritmo
taskbar-show-pace-description = Una marca donde estaría el uso ahora con un consumo uniforme.
taskbar-show-pace-percentage = Mostrar el ritmo en porcentaje
taskbar-show-pace-percentage-description = Muestra cuánto se desvía tu consumo del previsto a un ritmo uniforme.
taskbar-color-pace = Colorear el indicador de ritmo
taskbar-color-pace-description = El rojo indica déficit y el verde, reserva.
taskbar-pace-sign = Signo del ritmo
taskbar-pace-sign-deficit = + para déficit
taskbar-pace-sign-reserve = + para reserva
taskbar-all-accounts = Combinar todas las cuentas
taskbar-all-accounts-description = Muestra el total de todas las cuentas activas de este proveedor: el promedio restante y cuántas aún tienen cuota. La ventana emergente lista cada cuenta.
taskbar-all-accounts-title = { $provider } · todas las cuentas
taskbar-accounts-free = Cuentas con cuota: { $free } de { $total }
taskbar-accounts-next = La próxima vuelve en { $time } · { $clock }
taskbar-menu-edit = Editar este widget
taskbar-content = Contenido
taskbar-content-hint = Lo que el widget escribe junto a su gráfico.
taskbar-reset-time = Hora de reinicio
taskbar-reset-time-description = Cuándo se reinicia cada cuota.
taskbar-reset-off = Desactivado
taskbar-reset-countdown = Tiempo restante
taskbar-reset-clock = Hora del reloj
taskbar-cycle = Alternar widgets con la rueda del ratón
taskbar-cycle-description = Muestra un widget a la vez; desplaza la rueda sobre él para pasar al siguiente.
taskbar-card-tokens = { $count } tokens
taskbar-click = Al hacer clic se abre
taskbar-click-description = La página del popup que abre un clic en un widget.
taskbar-click-nearest = Inicio, o la pestaña si no está en Inicio
taskbar-click-tab = Pestaña del proveedor
taskbar-click-home = Inicio

# src/ui/settings_window/notifications.rs
follow-do-not-disturb = Pausar con No molestar

# src/ui/settings_window/notifications.rs
follow-do-not-disturb-description = Mientras No molestar o Concentración de Windows esté activo, se omiten las notificaciones y los sonidos quedan apagados. Los resultados de tus acciones se siguen mostrando.

# src/ui/settings_window/advanced.rs
performance = Rendimiento

# src/ui/settings_window/advanced.rs
game-mode = Modo juego

# src/ui/settings_window/advanced.rs
game-mode-description = Consulta límites y uso con menos frecuencia, se ejecuta con prioridad baja y pausa las notificaciones. Automático lo activa cuando un juego pasa a primer plano y lo mantiene hasta que se cierra.

# src/settings.rs
game-mode-off = Desactivado

# src/settings.rs
game-mode-automatic = Automático

# src/settings.rs
game-mode-always = Siempre

# src/ui/settings_window/notifications.rs
notify-game-mode-changes = Cambios del modo juego

# src/ui/settings_window/notifications.rs
notify-game-mode-changes-description = Avisa cuando el modo juego se activa o se desactiva

# src/surfaces/notifications.rs
game-mode-on-title = Modo juego activado

# src/surfaces/notifications.rs
game-mode-on-body = Se consultan los límites con menos frecuencia y se pausan las notificaciones

# src/surfaces/notifications.rs
game-mode-on-game-body = { $game } está en ejecución. Se consultan los límites con menos frecuencia y se pausan las notificaciones

# src/surfaces/notifications.rs
not-a-game = No es un juego

# src/ui/settings_window/advanced.rs
add-a-game = Añadir un juego

# src/ui/settings_window/advanced.rs
add-a-game-description = Los juegos que conoce Windows Game Bar y los de Steam, Epic, GOG y Xbox se detectan solos. Añade aquí cualquier otro programa.

# src/ui/settings_window/advanced.rs
never-a-game-path = Nunca es un juego · { $path }

# src/surfaces/notifications.rs
game-mode-off-title = Modo juego desactivado

# src/surfaces/notifications.rs
game-mode-off-body = Vuelven las consultas y notificaciones normales

# src/ui/settings_window/command_palette.rs
command-palette = Command Palette

stream-deck = Stream Deck

# src/ui/settings_window/command_palette.rs
install = Instalar

# src/ui/settings_window/command_palette.rs
cmdpal-extension = Extensión de Command Palette

# src/ui/settings_window/command_palette.rs
cmdpal-description = Añade Minibar a la Command Palette de PowerToys: escribe un proveedor para ver sus límites o ancla bandas al Dock. La instalación requiere aprobación de administrador.

# src/ui/settings_window/command_palette.rs
cmdpal-installed-hint = Instalada. Escribe «minibar» o el nombre de un proveedor en Command Palette, o ancla bandas desde Editar Dock.

# src/ui/settings_window/command_palette.rs
cmdpal-downloading = Descargando la extensión…

# src/ui/settings_window/command_palette.rs
cmdpal-installing = Esperando al instalador. Aprueba la solicitud de administrador para continuar.

# src/ui/settings_window/command_palette.rs
cmdpal-installing-short = Instalando…

# src/ui/settings_window/command_palette.rs
cmdpal-removing = Quitando la extensión…

# src/ui/settings_window/command_palette.rs
cmdpal-failed = No se pudo instalar ni quitar la extensión.

# src/ui/settings_window/command_palette.rs
cmdpal-reinstall = Reinstalar

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands = Bandas del Dock

# src/ui/settings_window/command_palette.rs
cmdpal-dock-bands-caption = Cada banda aparece en la configuración del Dock de Command Palette. Ánclala desde Editar Dock y elige su posición.

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands = No hay bandas

# src/ui/settings_window/command_palette.rs
cmdpal-no-bands-description = Añade una banda para anclar los límites de un proveedor al Dock.

# src/ui/settings_window/command_palette.rs
cmdpal-add-band = Añadir banda

# src/ui/settings_window/command_palette.rs
cmdpal-band = Banda { $v0 }

# src/ui/settings_window/command_palette.rs
cmdpal-band-removed = Banda quitada

# src/ui/settings_window/command_palette.rs
cmdpal-remove-band = Quitar banda

# src/ui/settings_window/command_palette.rs
cmdpal-content-hint = El Dock muestra una banda como un título sobre un subtítulo.

# src/ui/settings_window/command_palette.rs
cmdpal-indicators-hint = Hasta 2 cuotas: una ocupa el título y el subtítulo; dos, una línea cada una.

# src/ui/popup_window/ui/cards.rs
tibo-banked-reset = Tibo Banked Reset™

# src/ui/popup_window/ui/cards.rs
banked-reset-credit = Restablecimiento guardado

# src/ui/popup_window/ui/cards.rs
before-when = Antes de { $when }

# src/ui/popup_window/ui/cards.rs
time-ago = hace { $time }

new-codex-banked-reset-info = Nueva información de restablecimiento guardado de Codex

a-possible-codex-reset-is-expected-before-when-within-countdown = Se espera un posible restablecimiento de Codex antes de { $when } (en menos de { $countdown })

label-possible-reset-before-when-within-countdown = { $label }: posible restablecimiento antes de { $when } (en menos de { $countdown })

# src/ui/popup_window/ui/cards.rs
time-late = { $time } de retraso

# Floating usage panel
popup-floating = Panel flotante
linux-popup-keep-open = Mantener abierto
linux-popup-keep-open-description = Mantener el panel abierto al cambiar de aplicación. En Wayland, haz clic derecho en la cabecera del panel y elige «Siempre encima» en el menú de ventanas del escritorio, si está disponible.
linux-popup-unpin = Desanclar panel
popup-floating-description = Mantén el panel abierto y arrastra su cabecera a otra posición o monitor.
popup-always-on-top = Siempre visible
popup-always-on-top-description = Mantener el panel encima de otras aplicaciones y abierto al cambiar de aplicación.
popup-position = Posición del panel
popup-position-description = La posición se recuerda entre sesiones.
popup-reset-position = Restablecer posición
popup-placement = Posición de la ventana
popup-placement-description = Dónde se abre la ventana en la pantalla. Automático la abre junto a la bandeja o la barra de tareas.
popup-placement-auto = Automático
popup-placement-top-left = Arriba a la izquierda
popup-placement-top-center = Arriba al centro
popup-placement-top-right = Arriba a la derecha
popup-placement-bottom-left = Abajo a la izquierda
popup-placement-bottom-center = Abajo al centro
popup-placement-bottom-right = Abajo a la derecha
linux-popup-placement-description = Dónde se abre la ventana en la pantalla.
linux-popup-placement-wayland = En Wayland, el escritorio decide dónde se abren las ventanas, así que esto solo se aplica en sesiones X11.
popup-close = Cerrar panel

show-popup-action-bar = Mostrar barra de acciones del panel emergente
show-popup-action-bar-description = Mostrar el título y las acciones en el panel emergente normal. Los paneles flotantes siempre muestran esta barra.

# src/ui/settings_window/activation.rs
use-banked-resets-automatically = Usar restablecimientos acumulados automáticamente

# src/ui/settings_window/activation.rs
spends-a-banked-reset-shortly-before-it-expires = Aplica un restablecimiento acumulado poco antes de que caduque para no perderlo. Se omite mientras los límites no tengan nada que borrar.

# src/ui/settings_window/activation.rs
use-before-expiry = Usar antes de caducar

# src/ui/settings_window/activation.rs
how-long-before-a-banked-reset-expires-it-is-applied = Cuánto tiempo antes de caducar se aplica un restablecimiento acumulado.

# src/ui/settings_window/providers/page.rs
automatic-resets = Restablecimientos automáticos

# src/app/auto_reset.rs
banked-reset-applied-automatically = Restablecimiento acumulado aplicado automáticamente

# src/providers/instances.rs
this-provider-has-no-banked-resets = Este proveedor no tiene restablecimientos acumulados.

# src/app/auto_reset.rs
banked-reset-applies-in-minutes = El restablecimiento acumulado se aplicará en { $minutes } min

# src/ui/settings_window/notifications.rs
before-an-automatic-reset = Antes de un restablecimiento automático

# src/ui/settings_window/notifications.rs
warns-before-a-banked-reset-is-applied-automatically = Avisa 10 minutos antes de aplicar automáticamente un restablecimiento acumulado.

# src/app/auto_reset.rs
apply-reset-now = Aplicar ahora

# src/app/auto_reset.rs
skip-automatic-reset = Cancelar

# src/app/auto_reset.rs
banked-reset-applied = Restablecimiento acumulado aplicado

# src/ui/settings_window/providers/page.rs
claude-other-account-needs-cli = Las cuentas adicionales de Claude necesitan la CLI de Claude Code. La copia integrada en la app de Claude solo sirve a la cuenta de la propia app.
# src/surfaces/tray.rs
linux-no-tray-title = No se encontró la bandeja del sistema

# src/surfaces/tray.rs
linux-no-tray-body = Activa la extensión AppIndicator para ver Codex Minibar en el panel. Vuelve a iniciar Codex Minibar para abrirlo.

# src/ui/settings_window/general.rs
start-at-login = Iniciar al iniciar sesión

# src/ui/settings_window/general.rs
linux-popup-shortcut-description = Añade un atajo personalizado en la configuración de teclado de tu escritorio que ejecute este comando para mostrar u ocultar la ventana emergente.

# src/ui/settings_window/general.rs
copy-command = Copiar comando

# src/ui/settings_window/general.rs
command-copied = Comando copiado

# src/ui/settings_window/about.rs
linux-about-tagline = Compañero gratuito y de código abierto para los límites de uso, reinicios y gastos de tus suscripciones de IA, en la bandeja del sistema.

# src/ui/settings_window/advanced.rs
linux-save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user = Guarda todos los ajustes en un archivo .toml. Las claves guardadas permanecen cifradas en este equipo.

# src/ui/settings_window/appearance.rs
linux-windows = Sistema

# src/ui/settings_window/appearance.rs
linux-windows-follows-your-system-accent = Sistema sigue el color de acento de tu escritorio.

# src/ui/settings_window/appearance.rs
linux-windows-default = Predeterminada del sistema

# src/ui/settings_window/appearance.rs
linux-popup-theme-description = Solo cambia la ventana emergente. Los ajustes mantienen su propio aspecto.

# src/ui/settings_window/appearance.rs
linux-glide-transitions-in-the-popup-and-settings-windows-own-animation = Transiciones suaves en la ventana emergente y en los ajustes. También se respeta el ajuste de animaciones de tu escritorio.

# src/ui/settings_window/providers/dialog.rs
linux-saved-in-windows-user-storage-never-in-the-settings-file = Cifrada con una clave del llavero del sistema, nunca en el archivo de ajustes.

# src/ui/settings_window/providers/dialog.rs
linux-credential-saved-in-windows-user-storage = Credencial guardada, cifrada con el llavero del sistema.

# src/ui/settings_window/providers/dialog.rs
linux-api-key-saved-in-windows-user-storage = Clave de API guardada, cifrada con el llavero del sistema.

# src/ui/settings_window/providers/page.rs
linux-saved-in-windows-user-storage = Cifrada con el llavero del sistema

# src/ui/settings_window/general.rs
linux-applies-immediately-to-every-app-window-and-notification-auto-fol = Se aplica inmediatamente a todas las ventanas y notificaciones de la aplicación. Automático sigue el idioma del sistema.

# src/ui/settings_window/providers/dialog.rs
linux-runs-claude-code-s-own-login-for-name-with-its-config-folder-as-c = Ejecuta el inicio de sesión de Claude Code para { $name }, usando su carpeta de configuración como CLAUDE_CONFIG_DIR. El inicio de sesión permanece en esa carpeta, donde Claude Code lo mantiene actualizado.

# src/ui/settings_window/advanced.rs
linux-add-a-game-description = Los juegos iniciados por Steam y los de las bibliotecas de Steam o Heroic se detectan solos. Añade aquí cualquier otro programa.
linux-popup-shortcut-native-description = Se guarda en los ajustes de teclado de tu escritorio. Los cambios se aplican de inmediato.
linux-popup-shortcut-choose = Definir atajo
linux-popup-shortcut-dialog-hint = Pulsa la combinación de teclas que quieras usar. Se guardará como atajo personalizado en los ajustes de teclado de tu escritorio.
linux-popup-shortcut-needs-modifier = Incluye Ctrl, Alt o Super, o usa F13–F24.
linux-popup-shortcut-save-failed = El escritorio no aceptó el atajo. Reinténtalo o añade el comando en sus ajustes de teclado.
linux-reads-subscription-quota-from-your-existing-official-agy-windows = Lee la cuota de suscripción desde tu inicio de sesión oficial actual de agy.
linux-folder-with-agy-exe-agy-cmd-or-agy-ps1-leave-empty-to-find-it-aut = Carpeta con el ejecutable agy. Déjalo vacío para encontrarlo automáticamente.

linux-folder-with-grok-cli = Carpeta con el ejecutable grok. Déjala vacía para buscarlo automáticamente.
linux-folder-with-command-code-cli = Carpeta con command-code o cmd. Déjala vacía para buscarlo automáticamente.

usage-currency = Moneda de los costes
usage-currency-description = Mostrar los costes, incluido el historial, al último tipo de cambio disponible.
currency-unavailable = Tipo no disponible; se muestra USD
currency-cached = Tipo guardado
currency-latest = Último tipo
currency-usd = Moneda de costes: USD
currency-daily-cost = Coste diario en la moneda elegida
currency-cost-by-model = Coste por modelo
no-matching-currencies = No hay monedas coincidentes
currency-symbol = Símbolo de moneda
currency-symbol-description = Se muestra tal como se escribe, con espacios incluidos. Déjalo vacío para usar el predeterminado.
currency-symbol-position = Posición del símbolo
currency-symbol-before = Antes del importe
currency-symbol-after = Después del importe
currency-source = Tipos de cambio de Exchange Rate API
reads-workbuddy-token-history-from-your-local-workbuddy-transcripts = Lee el historial de tokens de tus registros locales de sesiones de WorkBuddy.

freebuff-daily-hours = Horas diarias
freebuff-wallet = Monedero
freebuff-cli-folder = Carpeta de la CLI de Freebuff
freebuff-cli-folder-description = Carpeta que contiene el ejecutable de Freebuff. Déjala vacía para buscarlo automáticamente.
freebuff-sign-in-found = Se encontró una sesión de Freebuff en este dispositivo.
freebuff-sign-in-required = Abre Freebuff e inicia sesión.
freebuff-runtime-description = Lee las horas diarias y el saldo del monedero de tu cuenta de Freebuff.
freebuff-sign-in-rejected = Freebuff ha rechazado tu sesión. Vuelve a iniciar sesión en Freebuff.
freebuff-keychain-unavailable = No se pudo leer el token de Freebuff del almacén de credenciales del sistema.
freebuff-quota-unavailable = Freebuff no ha indicado ninguna cuota para esta cuenta.

muse-cli-folder = Carpeta de Muse Code CLI
muse-cli-folder-description = Carpeta que contiene el ejecutable muse. Déjala vacía para buscarla automáticamente.
muse-sign-in-found = Se encontró un inicio de sesión de Muse Code en este dispositivo.
muse-sign-in-required = Ejecuta `muse login` para iniciar sesión en Muse Code.
muse-runtime-description = Lee tu plan de Muse Code, el uso de 5 horas y semanal, y el historial de tokens desde tu sesión de Muse Code CLI.
muse-sign-in-rejected = Muse Code rechazó tu inicio de sesión. Vuelve a ejecutar `muse login`.
muse-device-login-required = Muse Code necesita un inicio de sesión de dispositivo. Vuelve a ejecutar `muse login`.
muse-keychain-unavailable = No se pudo leer el token de Muse Code del almacén de credenciales del sistema.
muse-payment-required = Muse Code necesita un método de pago. Completa la facturación en dev.meta.ai.
muse-no-subscription = No hay ninguna suscripción de Muse Code activa para este inicio de sesión.

add-activation-provider-in-providers-first = Primero añade Codex, Claude o Antigravity en Proveedores.
quota-pool = Grupo de cuota
both = Ambos
provider-pool-label = { $provider } · { $pool }
automatic-activation-pool = Activación automática · { $pool }

quota-history = Historial de límites
quota-history-reset = Reinicio detectado
quota-history-before = Antes { $value }
quota-history-since = Sin cambios desde { $when }
quota-history-gap = Sin mediciones
quota-zoom-in = Acercar
quota-zoom-out = Alejar
quota-zoom-help = Gira la rueda para cambiar el zoom. Arrastra para desplazarte. Doble clic para alternar el zoom.
quota-history-summary = Uso medio { $average }% · Límite alcanzado en { $hits } de { $total } períodos
quota-history-summary-left = Saldo medio restante { $average }% · Límite alcanzado en { $hits } de { $total } períodos

taskbar-hover = Widget
taskbar-hover-description = Elige las tarjetas de Inicio, de la pestaña del proveedor y de la vista previa al pasar el cursor sobre el widget de la barra de tareas.

account-group = Grupo de cuentas
group-overview = Resumen
account-group-hint = Suma los límites de las cuentas seleccionadas de este proveedor.
create-account-group = Crear grupo
account-group-required = Escribe un nombre de grupo y selecciona al menos una cuenta disponible.
account-group-exists = Este proveedor ya tiene un grupo con ese nombre.
disband-account-group = Disolver grupo
disband-account-group-confirm = Se eliminará el grupo «{$name}». Las cuentas ({$count}) seguirán disponibles por separado, conservando su configuración e historial de uso. Los widgets vinculados a este grupo se desactivarán.
account-group-disbanded = Grupo «{$name}» disuelto
account-group-shared = Compartido (predeterminado)
account-group-standalone = Independiente
show-group-on-home = Mostrar resumen del grupo en Inicio
show-group-on-home-hint = Muestra los límites combinados de todas las cuentas de este grupo en la pestaña Inicio.
combine-group-in-usage = Combinar grupo en Uso
combine-group-in-usage-hint = Suma las cuentas de este grupo en una sola entrada en el widget de Uso de Inicio y en la pestaña Uso.
show-account-individually-on-home = Mostrar esta cuenta por separado en Inicio
show-account-individually-on-home-hint = Añade una tarjeta individual para esta cuenta en Inicio junto al resumen del grupo o en su lugar.

home-widgets = Widgets de Inicio
home-widgets-hint = Arrastra widgets a Inicio para añadirlos o arrástralos de vuelta aquí para quitarlos.
home-widgets-hint-wayland = Haz clic en un widget para añadirlo a Inicio, o haz clic en × en Inicio para quitarlo.
home-widget-added = Añadido
home-widget-remove = Quitar de Inicio
home-widget-drop-to-add = Suelta aquí para añadir a Inicio
home-widget-drop-to-remove = Suelta aquí para quitar de Inicio
home-widget-sample = Muestra
home-empty-title = Inicio está vacío
home-empty-hint = Edita Inicio para añadir widgets de tus proveedores habilitados.

# src/providers/registry.rs (beta providers)
beta = Beta
beta-provider-tooltip = Nuevo en Minibar y aún probado con pocas cuentas. Informa en GitHub de cualquier cosa que parezca incorrecta.
premium-requests = Solicitudes premium
chat = Chat
mcp-tools = MCP
edit-predictions = Predicciones de edición
github-token = Token de GitHub
minibar-forgets-the-saved-token-of-name-copilot = Minibar olvida el token guardado de { $v0 }. Sigue funcionando con un inicio de sesión de Copilot en tu editor.
minibar-forgets-the-saved-key-of-name = Minibar olvida la clave guardada de { $v0 }.
api-key-from-the-environment = Clave de API del entorno
copilot-editor-sign-in = Inicio de sesión de Copilot en tu editor
zed-sign-in = Inicio de sesión del editor Zed
copilot-provider-description = Lee las cuotas de solicitudes premium y chat de Copilot desde el inicio de sesión de Copilot en tu editor o un token de GitHub.
zai-provider-description = Lee las cuotas de 5 horas, semanales y de MCP de un Z.ai GLM Coding Plan con una clave de API.
kimi-provider-description = Lee las cuotas de 5 horas, semanales y mensuales de Kimi Code con una clave de API de Kimi Code.
deepseek-provider-description = Lee el saldo de la API de DeepSeek con una clave de API.
zed-provider-description = Lee las predicciones de edición y el plan de Zed desde el inicio de sesión del editor Zed.
needs-a-copilot-sign-in-or-a-github-token = Necesita un inicio de sesión de Copilot o un token de GitHub
needs-a-github-token = Necesita un token de GitHub
sign-in-to-zed-first = Inicia sesión en Zed primero
using-the-zed-editor-sign-in = Usando el inicio de sesión del editor Zed
using-the-copilot-sign-in-from-your-editor = Usando el inicio de sesión de Copilot de tu editor
using-an-api-key-from-the-environment = Usando una clave de API del entorno
optional-only-needed-without-a-copilot-sign-in-in-your-editor = Opcional. Solo hace falta sin un inicio de sesión de Copilot en tu editor.
add-the-api-key-of-the-account-to-track-or-set-env = Añade la clave de API de la cuenta que quieres seguir o define { $env } antes de iniciar Minibar.
found-a-copilot-sign-in-on-this-pc = Se encontró un inicio de sesión de Copilot en este PC.
not-found-sign-in-to-copilot-in-your-editor-or-add-a-token-later = No encontrado. Inicia sesión en Copilot en tu editor o añade un token de GitHub más tarde.
found-an-api-key = Se encontró una clave de API.
add-its-api-key-in-providers-after-setup = Añade su clave de API en Proveedores después de la configuración.
found-a-zed-sign-in-on-this-pc = Se encontró un inicio de sesión de Zed en este PC.
not-found-sign-in-to-zed-before-enabling-it = No encontrado. Inicia sesión en Zed antes de activarlo.
daily-requests = Solicitudes diarias
tokens-per-minute = Tokens / min
groq-provider-description = Lee las cabeceras de límite diario de solicitudes y de tokens por minuto por modelo desde GroqCloud con una clave API (usa una solicitud por actualización).
groq-model = Modelo
groq-model-description = Modelo del que se consultan los límites. Déjalo vacío para llama-3.1-8b-instant.
github-cli-sign-in = Sesión de GitHub CLI
using-github-cli-sign-in = Usando la sesión de GitHub CLI
kimi-code-cli-sign-in = Sesión de Kimi Code CLI
using-kimi-code-cli-sign-in = Usando la sesión de Kimi Code CLI
optional-only-needed-without-kimi-cli-or-env = Opcional. Solo necesario sin sesión de Kimi Code CLI ni KIMI_CODE_API_KEY.

linux-game-mode-description = Consulta límites y uso con menos frecuencia, se ejecuta con prioridad baja y pausa las notificaciones. Automático se activa mientras un juego detectado está en ejecución.
linux-kiro-crew-folder-hint = Selecciona el ejecutable de Kiro Crew. La detección automática no está disponible en Linux.
linux-codex-folder-hint = Carpeta que contiene codex. Déjala vacía para detectarla automáticamente.
linux-claude-folder-hint = Carpeta que contiene claude. Déjala vacía para detectarla automáticamente.
linux-cursor-folder-hint = Carpeta que contiene cursor. Déjala vacía para detectarla automáticamente.
linux-kiro-folder-hint = Carpeta que contiene kiro. Déjala vacía para detectarla automáticamente.
linux-kiro-cli-folder-hint = Carpeta que contiene kiro-cli. Déjala vacía para detectarla automáticamente.
