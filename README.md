<img src="assets/rtr-icon.svg" alt="rtr routing mark: one command enters a selector and leaves on one of three profile lanes" width="72" height="72">

# rtr

Native profile launcher for Claude Code, Codex, and AGY.

rtr gives each Claude, Codex, or AGY profile its own native tool home, then launches
the real CLI directly. Use it when you want separate subscriptions, accounts,
settings, sessions, and skills without logging in and out.

## How it works

<img src="assets/rtr-flow.svg" alt="Launch flow. Two commands enter a selector: 'rtr codex -p personal' pins a profile and leaves the cursor unchanged, while a bare 'rtr codex' takes the next enabled profile in name order and advances the cursor. The selector feeds three isolated native homes — codex/oss, codex/personal, codex/work — each with its own CODEX_HOME. The selected lane, codex/personal, continues into 'exec codex', a direct child that inherits the terminal. The native home is created and its startup files synchronized under an exclusive lock before the cursor advances. Claude profiles receive CLAUDE_CONFIG_DIR and CLAUDE_SECURESTORAGE_CONFIG_DIR instead of CODEX_HOME.">

`--profile` pins a profile and leaves the rotation cursor unchanged; without it,
rtr rotates equally through enabled profiles with usage remaining, in name order by default. Use
`rtr weight` to set percentage shares. Either way the profile's native home is
prepared before the real CLI takes over the terminal.

## Install

```bash
make install
```

This builds a release binary and installs it to `~/.cargo/bin/rtr` by default.
Set `INSTALL_BINDIR` to choose another destination. The interactive session
picker is built into RTR; it requires a terminal and no additional executable.

## Quick Start

Create the starter config:

```bash
rtr init
```

Create profiles and sign in inside each isolated home:

```bash
rtr add claude work
rtr add codex personal
rtr add agy work
```

`rtr init` writes `[tools.agy]` only into a new config. In an existing config,
add `[tools.agy]` with `command = ["agy"]` first (for example with
`rtr config edit`).

Run an explicit profile:

```bash
rtr claude -p work --model claude-opus-4-6
rtr codex -p personal -m gpt-5.5 -c model_reasoning_effort=xhigh
rtr agy -p work
```

Omit `--profile` to rotate through enabled profiles for that tool:

```bash
rtr codex
rtr codex
```

Before launching, rtr prints the selected profile and requested model on stderr,
plus effort when supplied. Interactive terminals use color, matching the exit
reminder; non-TTY stderr and `NO_COLOR` use plain text. For example:

```text
rtr: starting claude in profile 'work' · model claude-opus-5-5 · effort xhigh
```

The settings reflect merged RTR defaults and command-line overrides. If no model
is supplied, the line says `model native default`. When the child exits, rtr
reports which profile ran and prints a copyable profile-bound resume command.

Give a low-quota profile a smaller share of automatic launches:

```bash
rtr weight                              # show all shares
rtr weight codex -p nik 25        # fix nik at 25%; others split 75%
rtr weight codex --reset                 # restore equal shares
```

Percentages are whole numbers from 0 to 100; `25%` also works. Overrides stay
fixed while enabled profiles without an override divide the remainder equally.
Every change prints the resulting distribution. A 0% profile remains available
with `--profile`. These are shares of automatic launches and fork destinations,
not token quotas or elapsed time. `rtr ls` also shows the effective `SHARE`.

Use `--` when a child argument should not be parsed by rtr:

```bash
rtr codex -- --profile native-codex-profile
```

`-p` / `--profile` remains an rtr option anywhere before `--`, so it can be
appended to a shell alias that already supplies native arguments. When known
singleton native options such as `--model` or `--effort` repeat, the rightmost
one wins and rtr removes the earlier duplicates before launching the child.

Pause a profile and bring it back later:

```bash
rtr disable codex personal
rtr enable codex personal
```

Temporarily use the real CLI's default home when an isolated profile home is
unusable, then restore isolation:

```bash
rtr bypass codex personal
rtr codex -p personal
rtr unbypass codex personal
```

Find or edit the active config, repair a profile in place, or remove one:

```bash
rtr config
rtr config edit
rtr fix codex personal
rtr rm codex personal
```

`rm` prints the exact native-home path and confirms before deleting its auth,
settings, and sessions. Use `--yes` only when confirmation is handled elsewhere.

Discover the isolated homes owned by rtr:

```bash
rtr paths
rtr paths -j
```

The human output is for inspection. Local integrations such as `tokens` should
consume the versioned JSON contract instead of parsing presentation text.

Search every native conversation across all configured profiles:

```bash
rtr sessions
```

The picker ANDs case-insensitive literal substring terms across titles, project
paths, IDs, first prompts, and the complete user/assistant dialogue. Complete
title matches rank first, then other metadata hits, then dialogue-only hits;
each group is newest first. `Enter` forks the
selected conversation, `Ctrl-R` resumes it in place, and `Ctrl-F` explicitly
forks it. Rows show titles, relative ages, agent/profile, and project names as
space allows.
`Tab` switches between **Conversation** and **Details** with full identity and
requested launch settings. Search lands on the newest matching message;
`Ctrl-N` / `Ctrl-B` move between matching messages.
The preview moves below the list in narrow terminals; `Ctrl-U` / `Ctrl-D`
scroll it and `Alt-P` toggles it.

A private persistent index under `$RTR_STATE_DIR/session-index/` reuses unchanged
transcripts and continues appended files from their saved offsets. Metadata stays
selectable while background indexing runs; its counter shows progress on a cold
cache. Warm opens paint cached rows and search mapped dialogue immediately, then
reconcile changed transcripts after the first frame. Conversation
scrolling can reach older indexed messages beyond the initial recent tail. `Alt-H`
toggles current-directory scope, `Alt-T` cycles agents, `Alt-A` cycles profiles,
`Alt-R` refreshes, and `Alt-Y` copies the selected action's command. `F1` shows
all controls. Current-directory sessions come first when the query is empty.

Open an exact native ID or exact native name directly:

```bash
rtr resume <session-id-or-name>
rtr fork <session-id-or-name>
rtr fork <session-id> -p work -d personal
```

Without an exact selector, both commands open the same picker: **Enter follows
the command** (`fork` or `resume`), while `Ctrl-F` / `Ctrl-R` always choose the
explicit action. With `--to-profile`, Ctrl-R is unavailable. The launch line displays RTR's merged model and effort
arguments; unspecified settings are labeled as native defaults.

Use `--tool`, `--profile`, or `--here` to narrow the source. Forks select the next
enabled, non-limited profile other than the source, honoring relative shares among the remaining profiles. With only the source usable, it forks in place and says so. Optional
`--to-profile` chooses an enabled destination without advancing rotation. A fork
into another profile copies native history under a fresh ID and resumes it there;
the source stays unchanged. The menu's existing fork actions use this behavior too.

Resume always uses the original isolated home, even when that profile is disabled
or normally bypassed, without changing rotation. Forks also use isolated homes,
including destinations configured for ordinary bypass launches. Use
`rtr sessions --here` to browse the current directory's conversations, or add
`--list` / `--json` for noninteractive output.

Rename the active conversation with the native `/rename` command in either
Claude Code or Codex. RTR reads those native names rather than maintaining a
second naming database. Claude's display priority is agent name, custom `/rename`
title, then generated title.

Exact IDs use filename lookup and read only matched histories plus the small
native name index. A missing UUID reports the searched homes and opens an empty
current-directory picker (or exits nonzero without a terminal). Sessions found
only in `~/.claude` or `~/.codex` are reported as started outside rtr; importing
them is not supported.

Codex segments appear as one thread using their live inherited history. Exec
runs and subagents are hidden by default; use `--include-non-conversations` with
`sessions`, `fork`, or `resume` to include them in the picker or list. Their
exact IDs remain resolvable. The Conversation preview opens at the newest
message; Ctrl-U scrolls toward older messages and Ctrl-D returns toward newer ones.

### Unattended usage failover

```sh
rtr session <session-id> -t claude -j
rtr fork <session-id> --no-picker -n -j
rtr fork <session-id> --no-picker --report /tmp/move.json
rtr clear-limit claude work
```

`session` inspects one exact ID, without a picker. Its versioned JSON includes
model, effort, and the newest turn's usage limit, timestamp, reset, and active
state. Copies retain history but do not attribute inherited limits to their new
profile. Automatic launches and forks skip limited profiles; when none are
usable they exit **75**, name the earliest reset, and consume no rotation slot.
Explicit `--profile` / `--to-profile` selections and resumes warn when their
profile is limited, then obey. Human-readable reset times use local time; JSON
timestamps remain UTC.

Forks and resumes preserve model and effort: explicit arguments after `--` win,
then the conversation's last settings, then configured tool arguments. An
inherited Codex model absent from the destination's `models_cache.json` falls
back to the configured default, with a notice. Service tier remains explicit.

Dry runs print the proposed destination and settings without writing state,
copying, or launching. The real destination can change before the actual fork.
`--report` replaces its previous file and atomically publishes the prepared
source, destination, fresh copied ID (null for a native in-place fork), model,
and effort before launch; exit 75 reports `destination: null` and reset details.
Other failures leave no report. `--no-picker` rejects missing or ambiguous
selectors. See [the v1 contracts](docs/usage.md#usage-limits-and-watchdogs).

Usage holds expire at reset, after a newer successful turn, or after
`clear-limit`. Unknown resets have a bounded **15-minute hold** from the error's
timestamp. `rtr ls` shows remembered active limits in STATE, alongside `disabled` when
the owner has also disabled the profile. Quota observations
and fork attribution live in separate private JSON files; `state.toml` remains
compatible with older RTR releases.

## Commands

```text
rtr init [-f]
rtr add <claude|codex|agy> <name>
rtr rm <claude|codex|agy> <name> [-y]
rtr fix <claude|codex|agy> <name>
rtr config [--color <auto|always|never>] [edit]
rtr claude [-p <name>] [claude args...]
rtr codex  [-p <name>] [codex args...]
rtr agy    [-p <name>] [agy args...]
rtr enable <claude|codex|agy> <name>
rtr disable <claude|codex|agy> <name>
rtr bypass <claude|codex|agy> <name>
rtr unbypass <claude|codex|agy> <name>
rtr weight [claude|codex|agy] [--color <auto|always|never>]
rtr weight <claude|codex|agy> -p <name> <percent>
rtr weight <claude|codex|agy> --reset
rtr paths [-j] [--color <auto|always|never>]
rtr sessions [-t <claude|codex>] [-p <name>] [--here]
             [-q <text>] [-l|-j]
rtr resume [session-id-or-name] [-t <claude|codex>]
           [-p <name>] [--here] [-- native args...]
rtr fork [session-id-or-name] [-t <claude|codex>]
         [-p <name>] [--here] [-d <name>] [-- native args...]
rtr session <session-id> [-t <claude|codex>] [-p <name>] [-j]
rtr clear-limit <claude|codex> <name>
rtr ls [-a] [--color <auto|always|never>]
rtr show <claude|codex|agy> <name>
rtr status [tool]
```

`rtr ls` combines profile state with recorded launch counts. It includes unused
profiles with zero runs and separates historical usage for removed profiles.
Counts cover the current local day by default; use `--all` for all-time usage.
A footer tip reminds you of that option. The `FAILED` column counts non-zero or
unavailable child exits.

`ls`, `weight`, `paths`, and `config` use color when stdout is a terminal. Cyan identifies
agents and path basenames; enabled profiles are green, bypassed/missing homes
yellow, and nonzero failure counts red. Headers and secondary text are dimmed.
`NO_COLOR` disables automatic color when nonempty; `--color=always` or `never`
overrides detection. Pipes and redirects are plain by default, and JSON always
remains plain. `rtr config` still emits only the exact config path.

## Configuration

Run `rtr config` to print the resolved path, or `rtr config edit` to open an
existing config with `$VISUAL` or `$EDITOR`. The default path is
`~/.config/rtr/config.toml`.

```toml
[tools.claude]
command = ["claude"]
args = ["--effort", "max", "--model", "claude-opus-5"]
copy = [
  { source = "~/.skills", destination = "skills" },
  { source = "shared/CLAUDE.md", destination = "CLAUDE.md" },
]

[tools.claude.profiles.work]

[tools.codex]
command = ["codex"]
args = ["-m", "gpt-5.6-sol", "-c", "model_reasoning_effort=max"]

[tools.codex.profiles.personal]

[tools.agy]
command = ["agy"]
args = ["--model", "<model>", "--effort", "high"]

[tools.agy.profiles.work]
[tools.agy.profiles.personal]
```

`copy` belongs to the tool, so every non-bypassed isolated launch refreshes the
listed files or directories in whichever profile was selected. Sources use the
user home for `~/...` and the rtr config directory for relative paths.
Destinations use the selected profile home for both relative paths and `~/...`.
Omit `copy` to retain the built-in skills refresh (and optional legacy
`skills_source` override), or set `copy = []` to disable startup copying.

`args` supplies native CLI defaults to normal launches, resumes, and forks.
Explicit arguments replace matching `--model` / `--effort` defaults and matching
Codex `-c` keys; repeated dangerous-permission flags collapse to one.

Profiles are enabled by default. `rtr disable <tool> <name>` flips
`enabled = false` in place — comments preserved, native home and sign-in kept —
and removes the profile from explicit selection and automatic rotation until
`rtr enable <tool> <name>` restores it. You can also set
`enabled = false` by hand.

`rtr weight` persists `share_percent = 25` in a profile's table; omit the field
to share the remainder. Disabled profiles retain their setting but receive 0%.
Fixed enabled shares may not exceed 100%. If every enabled profile has a fixed
share, their total must be exactly 100%; RTR reports incomplete allocations
instead of increasing a fixed share. Use `rtr weight <tool> --reset` to remove
all overrides, including disabled profiles' settings.

`rtr bypass <tool> <name>` persists `bypass = true` and keeps
selecting the profile normally, but launches the real CLI with no native-home
override so it uses the default Claude, Codex, or AGY home. rtr does not create the
isolated home or run startup synchronization during bypassed launches.
`rtr unbypass` restores isolated launches.

Claude receives profile-specific `CLAUDE_CONFIG_DIR` and
`CLAUDE_SECURESTORAGE_CONFIG_DIR`. Codex receives profile-specific
`CODEX_HOME`. AGY has no home variable, so rtr passes
`--app_data_dir=<profile home relative to ~/.gemini>` directly after the AGY
executable and sets `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`; see [AGY profiles](#agy-profiles).
rtr does not read or copy credentials. Other environment variables pass through
unchanged, so `GEMINI_API_KEY` or `AGY_ADC_AUTH` in your shell applies to every
AGY profile.

## AGY profiles

rtr runs AGY (the Antigravity CLI, `agy`) in per-profile homes like Claude Code
and Codex. Sign in once per profile with `rtr add agy <name>`, then use
`rtr agy -p <name>` or plain `rtr agy` to rotate. An existing config needs
`[tools.agy]` with `command = ["agy"]` added (for example with `rtr config edit`)
before `rtr add agy <name>`; only `rtr init` writes it for new configs. This relies on two AGY
switches that are undocumented: they are absent from `agy --help`, the
[CLI reference](https://antigravity.google/docs/cli/reference.md), and the
changelog. rtr verified the profile isolation switches on AGY 1.5.22 and 1.5.23,
and an AGY update could change them.

**Supported builds.** Isolated AGY profiles work only with a build in rtr's
built-in list of verified builds, which covers AGY 1.5.22 and 1.5.23 for macOS
arm64. Any other executable is refused before anything is created or started:
another AGY version, another platform's build, a wrapper script, or a modified
file. After AGY updates itself, isolated launches are refused until the new
build is verified and added. Until then, `rtr bypass agy <name>` runs normal
AGY with its default home and keychain sign-in, and the profile's own sign-in
file is not used.

- **How it works.** rtr starts
  `agy --app_data_dir=<profile home relative to ~/.gemini> <args>` with
  `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`. The flag moves AGY's settings,
  conversations, history, and logs to `$RTR_STATE_DIR/homes/agy/<profile>`. The
  variable makes AGY keep its Google sign-in token only in
  `<profile home>/antigravity-oauth-token`, never in the OS keyring. `HOME` is
  unchanged, so git, ssh, and gh keep working for the agent.
- **Build guard.** On every isolated launch, rtr computes the SHA-256 of the
  file named first in `[tools.agy].command` (it reads the file, never runs it)
  and requires it to match a verified build. Put the real `agy` executable first
  in `command`. A file that does not match, or one rtr cannot resolve to an
  executable file, is refused with a pointer to `rtr bypass agy <name>`, and a
  refused `rtr add` leaves `config.toml` unchanged. rtr starts the exact file it
  hashed. It also refuses a user-supplied `--app_data_dir` anywhere in `command` or the
  arguments, and warns after `add` or `fix` if no sign-in file appeared.
- **New builds.** `scripts/verify-agy-build.sh [path/to/agy]` checks a build in
  a macOS sandbox and prints the entry to add to `AGY_VERIFIED_BUILDS` in
  `src/tool_specs.rs`; then rebuild and reinstall rtr. See
  [Verify a new AGY build](docs/usage.md#verify-a-new-agy-build).
- **Not yet verified.** A live Google sign-in in file mode has not been tested
  by rtr; your first `rtr add agy <name>` is that test.
- **Still shared.** `~/.gemini/config/` (skills, plugins, MCP servers, rules),
  plugin and MCP-server sign-ins, a saved Gemini API key, and `GEMINI_API_KEY`
  or `AGY_ADC_AUTH` set in your shell are shared by every AGY profile under
  your macOS login. A bypassed profile and plain `agy` use
  AGY's default home and its keychain item.
- **Quota and conversations.** rtr records AGY runs without quota-aware account
  rotation: it never skips an exhausted AGY account, and `rtr ls` shows `-` for
  AGY usage. Disable one with `rtr disable agy <name>`. `sessions`, `resume`,
  `fork`, and `session` do not cover AGY; use `rtr agy -p <name> -c` or
  `-r <id>`.
- **Arguments.** AGY's own `-p` means `--print`, so pass it after `--`:
  `rtr agy -p work -- -p "prompt"`.

A config with `[tools.agy]` is rejected by rtr builds older than this support.
See [AGY Profiles in docs/usage.md](docs/usage.md#agy-profiles) for the full
contract.

## Profile Home Discovery

`rtr paths` lists the resolved isolated native home for every configured Claude,
Codex, and AGY profile. It includes disabled, bypassed, and not-yet-created profiles
so historical usage remains discoverable. For a bypassed profile, `home` is
still its rtr-managed isolated home; current bypassed launches use the tool's
default home instead.

`rtr paths -j` emits the stable machine contract. Version 1 has a top-level
`version` and `profiles`; each profile has `tool`, `profile`, `home_env`, `home`,
`enabled`, `bypass`, and `exists`. AGY records have an empty `home_env` and an
extra `home_flag` of `"--app_data_dir"`; Claude and Codex records are unchanged. The command only resolves and checks paths:
it does not create homes, run startup synchronization, or inspect credentials
or sessions.

## Files

| Path | Purpose |
|---|---|
| `~/.config/rtr/config.toml` | Tool and profile config |
| `~/.local/state/rtr/homes/<tool>/<profile>/` | Isolated native tool home |
| `~/.local/state/rtr/state.toml` | Rotation cursors and weighted scheduling progress |
| `~/.local/state/rtr/quota.json` | Limits and success/manual-clear watermarks |
| `~/.local/state/rtr/fork-origins.json` | Exact inherited-byte boundaries for copied sessions |
| `~/.local/state/rtr/usage.jsonl` | Launch history and exit codes |

Set `RTR_CONFIG_DIR` and `RTR_STATE_DIR` to override the two base directories.

## More Detail

See [docs/usage.md](docs/usage.md) for config fields, startup synchronization,
profile selection rules, AGY profiles, errors, and environment details.

## Development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

See [docs/design.md](docs/design.md) and
[docs/architecture.md](docs/architecture.md) for design and internals.

### Short command forms

Profile management accepts `rtr enable codex personal` (likewise `add`, `rm`,
`fix`, `disable`, `bypass`, `unbypass`, `show`, and `clear-limit`). `-p personal`
and `--profile personal` remain equivalent alternatives. Conflicting positional
and flagged names fail before any action.

| Short | Long | Commands |
| --- | --- | --- |
| `-p` | `--profile` | Every command with a profile option |
| `-t` | `--tool` | `sessions`, `session`, `fork`, `resume` |
| `-j` | `--json` | `sessions`, `session`, `paths`, `fork` |
| `-l` | `--list` | `sessions` |
| `-a` | `--all` | `ls` |
| `-y` | `--yes` | `rm` |
| `-f` | `--force` | `init` |
| `-n` | `--dry-run` | `fork` (requires `-j`) |
| `-d` | `--to-profile`, `--to` | `fork` |

`--here`, `--no-picker`, `--report`, `--include-non-conversations`, `--reset`,
and `--color` keep their long forms. Existing long options keep working.
Native launch parsing is unchanged: rtr owns `-p` / `--profile` before `--`;
put native `-p` after `--`. On `fork` and `resume`, all native arguments must
follow `--`, including letters shared with rtr.

### Subscription usage in `ls`

`rtr ls` shows `LEFT`, `RESET` (local time), `AGE`, and `DETAIL` when space
permits. `LEFT` is the whole percentage remaining in the most used current
window; `AGE` appears from 15 minutes onward. Claude's tighter model-scoped
limit appears in `DETAIL`. Codex shows `cr <balance>` at 0% when paid credits
remain: a saturated subscription can still run on credits.

Figures come only from Claude's local usage cache and Codex's token-count
records, with no network requests. An ended reset window, unreadable data,
a missing snapshot, or a bypassed home shows `-`. A remembered quota hold wins
and shows `0%` with the hold's reset. These figures do not change routing.
Narrow panes omit home/share/count columns first, then usage details before
truncating identity; use a wider pane to see every column.
