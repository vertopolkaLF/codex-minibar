# Antigravity quotas

With an empty profile folder, the first Antigravity instance reuses the
default `agy` session from Windows Credential Manager or the Linux login
keyring (with a file fallback on Linux). Expired default sessions are refreshed
through `agy models`.

## Additional Google accounts

In Settings > Providers, add an Antigravity instance for each account. Set
**Antigravity profile folder** to the absolute path of that account's
`GEMINI_HOME`. For a signed-in T3 Code account, choose the directory
`<T3CODE_HOME>/userdata/providers/antigravity/<profile>` that contains
`antigravity-acp`.

With **Settings > Customize > Add T3 Code accounts automatically** on, Minibar
does this for you (`src/providers/antigravity/t3_sync.rs`). Once a minute, and
whenever settings change, it reads the `providerInstances` in T3 Code's
`userdata/settings.json` and adds an instance for each Antigravity account
that T3 Code runs, that is signed in and that no instance reads yet, named as
in T3 Code. The profile folder is the SHA-256 of T3 Code's instance id.

Onboarding offers the same switch on its provider step when T3 Code has
signed-in Antigravity accounts, and turns it on for the first setup.
Dismissing onboarding turns it back off and removes the accounts it added,
but keeps accounts imported while the window was open if following was
already on.

"Runs" follows T3 Code's own rule: an explicit `false` in `enabled` or
`config.enabled` turns an account off, and otherwise Antigravity is off unless
one of them is `true`. An account T3 Code does not list is off there, the
default `antigravity` profile included. T3 Code's home is `T3CODE_HOME`
(trimmed) or `~/.t3`. T3 Code resolves a relative `T3CODE_HOME` against its own
working folder, so Minibar skips the import then rather than guess.

Minibar never removes or renames instances, so an account dropped from T3 Code
keeps its instance and history until you remove it. Removing an Antigravity
profile in Minibar excludes that folder from automatic import. You can still
add the profile manually. A Settings edit applies
instance changes one by one, by id, so an account added in the background is
kept even when another instance is renamed or moved at the same moment.

You can also use the new instance's suggested folder and sign in with
`agy` 1.5.x. Create an empty directory at that path and run the following in
a terminal, substituting your profile folder:

| Shell | Command |
| --- | --- |
| PowerShell | `$env:GEMINI_HOME = 'C:\path\to\profile'; $env:SSH_CONNECTION = '127.0.0.1 0 127.0.0.1 0'; agy acp --login` |
| Bash | `GEMINI_HOME='/path/to/profile' SSH_CONNECTION='127.0.0.1 0 127.0.0.1 0' agy acp --login` |

Open the Google link printed by `agy`, choose the account and paste the
authorization code back into that terminal. SSH mode makes `agy` write
`antigravity-acp/antigravity-oauth-token` inside the profile. Profiles using
the older ACP `antigravity-acp/acp_token.json` format refresh directly through
Google OAuth. If both files are present, Minibar uses the CLI sign-in. Each
configured profile supplies its own quota and local history.

### Renewing profile sign-ins

The CLI sign-in's access token lasts an hour. T3 Code renews it whenever it
starts a session on the profile, so an account left idle there expires. When
Minibar finds it expired, it renews it the way T3 Code does
(`src/providers/antigravity/renew.rs`): it starts
`agy acp --gemini-dir <profile> --app-data-dir antigravity-acp` with
`GEMINI_HOME`, `SSH_CONNECTION` and `AGY_ACP_FORCE_FILE_STORAGE=1`, sends only
the ACP `initialize` and `authenticate` (`oauth-personal`) requests, and closes
agy's input so it exits on its own. agy exchanges the refresh token it stored at
sign-in and rewrites the token file, which Minibar then reads. No session
starts, so nothing is unpacked or recorded and no quota is used; it takes about
two seconds.

Minibar tries the configured or installed CLI first, then the copies T3 Code
keeps in `<T3CODE_HOME>/tools/<platform>-<arch>/versions/` for this
architecture, newest first, then those for other architectures of the same
platform. One binary reached through two paths is tried once. T3 Code's copies
are found only when `T3CODE_HOME` is unset, blank or absolute: T3 Code resolves
a relative one against its own working folder, so Minibar skips them rather
than guess, and does not fall back to `~/.t3`.

After each agy, the profile's token file decides: a current token ends the
renewal, even if agy reported an error, and an expired one moves on to the next
agy, even if agy answered. Only agy declining the account itself ends the
renewal early: `authenticate` failing with ACP's `auth_required` (-32000).
agy 1.5 answers a profile it cannot sign in with, such as a signed-out one,
with JSON-RPC's generic internal error (-32603), which a broken agy also
sends, so the remaining copies are still tried then. A reply must be a
JSON-RPC 2.0 response with exactly one of `result` and `error`, and an error
needs an integer `code` and a `message`. Renewal never signs in
interactively: agy gets Minibar itself as its `BROWSER`, started with
`--antigravity-discard-url`, which exits at once.

Each agy gets at most two minutes, counted from before Minibar starts it (a
slow start counts) to its exit, and a renewal at most three minutes across all
of them, not counting the wait for its turn behind other profiles. A profile
whose token turned current during that wait starts no agy, and neither does
one whose instance was turned off or changed meanwhile; that is checked again
before each agy. A watchdog thread enforces the deadline by ending agy together
with everything it started: a kill-on-close job object on Windows (agy starts
suspended until it is in the job), a process group elsewhere. Minibar writes
to agy on a thread of its own and waits for each write only until the
deadline, so a process that left agy's process group (`setsid`) and keeps its
input open without reading cannot hold the renewal turn. Outside Windows that
pipe is non-blocking, so the write itself gives up at the deadline and
Minibar's end is closed. Lines from agy over 1 MiB end the attempt. Failures
are logged in Minibar's own words, with the request and agy's numeric error
code but never agy's message text, which can carry sign-in links.

Renewals run one at a time, and a profile agy could not renew (for example a
signed-out account) waits ten minutes before the next attempt. Signing in again
from T3 Code is picked up on the next refresh.

[T3 Code's Antigravity profile isolation](https://github.com/pingdotgg/t3code/blob/main/docs/internals/providers.md)

## Quota requests

Minibar asks agy itself: `agy usage --json` (agy 1.5.22 and later,
`src/providers/antigravity/cli_usage.rs`). agy renews its own sign-in and
prints the subscription summary under `command.data.groups`, with snake_case
fields (`id`, `window`, `remaining_fraction`, `reset_time`). An unused 5h
bucket reports `1970-01-01T00:00:00Z`, which Minibar reads as no reset time.
agy does not report the plan, so the popup shows none then. The account name
still comes from the stored sign-in.

The default instance runs the configured or installed agy as is. agy reads
only the sign-in under its home folder and ignores `GEMINI_HOME`, so a
profile is read the way T3 Code reads it. Minibar picks a usage home for the
profile: T3 Code's `<profile>/usage-home` when it exists, so both apps share
one copy of agy's state, and otherwise
`<local app data>/antigravity-usage/<hash of the profile path>`. Before each
read it copies `antigravity-acp/antigravity-oauth-token` to
`<usage home>/.gemini/antigravity-cli/antigravity-oauth-token`, through a
staged file and one rename, because T3 Code may be reading the same copy. It
then runs the agy that renewal would use with `HOME` and `USERPROFILE` set to
the usage home, with `SSH_CONNECTION` and `AGY_ACP_FORCE_FILE_STORAGE=1`,
without the variables renewal clears, and on Linux with `SSL_CERT_FILE` set to
the system bundle unless one is already set. agy renews an expired token in
its copy, so this read never starts the ACP renewal below. The copy is never
written back.

The direct requests below remain as a fallback: when no agy is found (desktop
app only), when a profile has only an old ACP sign-in, and when `agy usage`
fails, for example on an older agy. A failure is logged once until it changes.

Direct quota requests use the Hub compatibility User-Agent
`antigravity/hub/2.9.1 windows/amd64`:

1. `POST https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist` resolves
   the account project and plan, preferring the paid tier name.
2. `POST https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary`
   reads the subscription quota groups for that project.

The existing Gemini and Claude + GPT metrics each show the most consumed known
allowance within their family, considering both five-hour and weekly buckets.
The percentage, reset timestamp, and duration always come from the same bucket.
Missing families remain unavailable; they do not inherit another family's quota.

Do not fall back to `fetchAvailableModels` or `retrieveUserQuota` to calculate
Antigravity subscription usage. Both endpoints can return 100% remaining for all
models even when the subscription's weekly quota has been consumed. A generic
`antigravity` User-Agent can also omit the Gemini group from the summary.
This was reproduced against the same signed-in account on 2026-10-20: the
model quota endpoint returned all-full fractions, while the Hub summary reported
`0.97032213` remaining for Gemini's weekly allowance (3% used after rounding).

Unknown or malformed quota fractions and failed summary requests remain errors
or unavailable metrics rather than becoming a synthetic 0% usage reading.
Genuine 100%-remaining summary buckets are valid and display 0% used.

Protocol reference:
[CodexBar's Antigravity remote fetcher](https://github.com/steipete/CodexBar/blob/main/Sources/CodexBarCore/Providers/Antigravity/AntigravityRemoteUsageFetcher.swift).

## Automatic and scheduled activation

Antigravity separates Gemini and Claude + GPT into two independent 5-hour session pools (`gemini-5h` and `3p-5h`), each gated by its own weekly quota (`antigravity-gemini-weekly` and `antigravity-3p-weekly`).

Both pools start **off** by default on every Antigravity instance because auto-activation spends user quota directly. In particular, auto-activating Claude + GPT 5h consumes roughly 10% of the weekly Claude + GPT allowance on its own over a week, so onboarding's global "Start 5-hour sessions automatically" toggle only ever enables Gemini 5h (`auto_activation`) and leaves `auto_activation_secondary` off. Both settings are exposed independently under Settings > Limit activation and Settings > Providers > Antigravity > Features.

Each pool activates only when its 5-hour window is inactive — either never used (`1970-01-01T00:00:00Z`, mapped to `resets_at == None`) or previously used and reset into Antigravity's sliding `now + 5h` placeholder (confirmed across three consecutive probes before firing, then checked to verify the post-activation reset timestamp froze) — and its matching weekly allowance is not exhausted. `AntigravityActivator` (`src/providers/antigravity/activate.rs`) runs headless `agy -p "Reply with letter a"` with:

- `--model` pinned to the target family (`gemini-4-hydrogen` or `claude-sonnet-5-5`),
- `--effort low` (retrying without `--effort` if `agy` rejects effort flags, then falling back once from `Available models:` if the model itself is unrecognized),
- `--output-format json`, `--disable-slash-commands`, `--print-timeout 110s`,
- `--settings '{"modelProvider":"","useG1Credits":false,"notifications":false,"agentMode":"","toolPermission":"strict"}'` so BYOK keys, credit overages, notifications, agent mode, and tool execution stay disabled.

Execution runs from an empty local-data workspace (`<local app data>/antigravity-activation`) with `BROWSER` overridden to Minibar's URL-discard argument, `renew::CLEARED_ENVIRONMENT` removed, and `SSH_CONNECTION` cleared on Windows default-profile runs so `agy` reads Windows Credential Manager. Isolated profile instances stage their `antigravity-oauth-token` into the profile's usage home under `cli_usage::home_lock`. Scheduled activations default to Gemini 5h and expose a per-rule Quota pool selector (`Gemini 5h`, `Claude + GPT 5h`, `Both`), while quiet periods pause all pools on the targeted instance.

## Local usage history

The default instance reads Antigravity conversation databases from
`~/.gemini/antigravity*`, `~/.config/antigravity`, and local T3 Code ACP
profiles that are not assigned to another Minibar instance. Set
`ANTIGRAVITY_DATA_DIR` to a comma-separated list of data directories to override
the native Antigravity paths. `T3CODE_HOME` overrides the T3 Code base directory
(`~/.t3` by default).

The scanner opens the databases read-only and uses recorded token counts.
Usage includes hourly and daily totals, a model breakdown, and API-equivalent
costs for models with known rates.
