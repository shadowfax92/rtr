# Usage

## Initialize

```bash
rtr init
```

This creates `~/.config/rtr/config.toml` with Claude, Codex, and AGY tool
entries (`[tools.agy] command = ["agy"]`).
`--force` replaces an existing file.

Create and sign in to native profiles:

```bash
rtr add claude work
rtr add codex personal
rtr add agy work
```

`rtr add` atomically adds the corresponding empty table, prepares the native
home and skills, and launches the tool. Adding an existing profile fails before
changing its config, home, skills, or launching a child.

The resulting config entries look like:

```toml
[tools.claude.profiles.work]

[tools.codex.profiles.personal]

[tools.agy.profiles.work]
```

Profiles are enabled by default. Use `rtr disable` / `rtr enable` (below) to
exclude one from selection and bring it back.

## Repair or Remove a Profile

If a profile's credentials become locked or otherwise stop working, relaunch
its normal sign-in flow inside the existing native home:

```bash
rtr fix codex personal
```

`fix` validates the existing profile, removes only recognized stale credential
locks in that profile home, runs startup synchronization, and launches the
configured tool there. It preserves auth data, settings, sessions, other
profile homes, and the automatic rotation cursor. Repair also works while a
profile is disabled. If the profile is bypassed, `fix` reports that fact but still repairs
and launches its isolated native home; normal launches remain bypassed.

Delete a profile and all tool-owned state in its native home with:

```bash
rtr rm codex personal
```

rtr prints the exact directory it will recursively delete and requires `y` or
`yes`. `--yes` skips the prompt for deliberate automation. The profile table is
removed without reformatting the rest of `config.toml`; remaining profiles
continue rotating even when the old cursor is larger than their new count.

## Configuration

Print the resolved config path without extra text:

```bash
rtr config
```

Open an existing config using `$VISUAL`, falling back to `$EDITOR`:

```bash
rtr config edit
```

`config edit` does not create a missing file; run `rtr init` first. The default
path is `~/.config/rtr/config.toml`.

```toml
[tools.claude]
command = ["claude"]
args = ["--effort", "max", "--model", "claude-opus-5"]
copy = [
  { source = "~/.skills", destination = "skills" },
  { source = "shared/CLAUDE.md", destination = "CLAUDE.md" },
]

[tools.claude.profiles.work]

[tools.claude.profiles.personal]
enabled = false

[tools.codex]
command = ["codex"]
args = ["-m", "gpt-5.6-sol", "-c", "model_reasoning_effort=max"]
skills_source = "shared/codex-skills"

[tools.codex.profiles.work]

[tools.codex.profiles.personal]
bypass = true

[tools.agy]
command = ["agy"]
args = ["--model", "<model>", "--effort", "high"]

[tools.agy.profiles.work]
[tools.agy.profiles.personal]
```

| Field | Meaning |
|---|---|
| `command` | Executable and immutable leading arguments; for AGY, `command[0]` must be the AGY executable itself (see [AGY Profiles](#agy-profiles)) |
| `args` | Native defaults for every launch; explicit runtime model/effort/config options override matching defaults |
| `copy` | Optional tool-level list of `{ source, destination }` startup mappings; `[]` disables startup copying |
| `skills_source` | Backwards-compatible skills source used only when `copy` is omitted; rejected for `agy` |
| `profiles.<name>.enabled` | Whether selection may use the profile; managed by `rtr enable <tool> <name>` / `rtr disable <tool> <name>` |
| `profiles.<name>.bypass` | Whether runs use the tool's default home instead of the isolated native home; managed by `rtr bypass <tool> <name>` / `rtr unbypass <tool> <name>` |

For `copy` sources, relative paths resolve from the rtr config directory and
`~` / `~/...` resolve from the user's home. Destinations must stay inside the
selected isolated profile home: relative paths and `~/...` both resolve from
that profile home, while absolute paths and `..` are rejected. A tool cannot
set both `copy` and `skills_source`. Configuration is strict: unsupported fields
are rejected instead of ignored.

## Launch a Profile Again

```bash
rtr claude -p work
rtr codex -p personal
rtr agy -p work
```

All tool-owned state remains isolated under rtr's state directory.

For Claude, rtr sets `CLAUDE_CONFIG_DIR` and
`CLAUDE_SECURESTORAGE_CONFIG_DIR` to the same profile home. Claude-owned user
settings, app state, sessions, plugins, and account context therefore remain
profile-specific. On macOS, Claude keeps credential secrets in Keychain and
uses the config path to qualify that service; rtr never accesses the secret.
Project `.claude/*` discovery still comes from the working tree.

For AGY, rtr passes `--app_data_dir` directly after the executable and sets
`AGY_CLI_FORCE_FILE_TOKEN_STORAGE`; see [AGY Profiles](#agy-profiles).

Pass tool arguments after the rtr arguments:

```bash
rtr claude -p work --model claude-opus-4-6
rtr codex -p personal -m gpt-5.5 -c model_reasoning_effort=xhigh
```

When the same option is present in tool-level `args`, the explicit invocation
wins. Codex `-c` entries merge by configuration key, so overriding
`model_reasoning_effort` does not discard an unrelated configured `-c` value.
The same rightmost-wins rule removes repeated known options within one
invocation, allowing a caller to override native defaults supplied by a shell
alias. `-p` / `--profile` remains rtr-owned anywhere before `--`, even after
those alias arguments.

Use `--` to force the rest of the command line to the child:

```bash
rtr codex -p personal -- --profile child-profile
```

## Automatic Rotation

Without `-p`, rtr shares launches equally among enabled profiles by
default, choosing them in lexicographic order and advancing a per-tool cursor:

```bash
rtr codex
rtr codex
rtr codex
```

A forced profile does not move that cursor. Profile preparation completes
before a cursor update is saved, so an invalid skills source does not consume a
turn.

To give a low-quota profile a smaller share, set its percentage:

```bash
rtr weight
rtr weight codex
rtr weight codex -p nik 25
rtr weight codex --reset
```

`weight` without a tool shows every tool; with a tool it shows just that tool.
Each edit prints the resulting allocation. Enter a whole percentage from 0 to
100; an optional `%` suffix is accepted. Profiles without an override split the
remainder equally, and percentages already set stay fixed:

| Action | nik | eng | work |
|---|---:|---:|---:|
| Default | 33.33% | 33.33% | 33.33% |
| Set nik to 25% | 25% | 37.5% | 37.5% |
| Set eng to 50% | 25% | 50% | 25% |

The table identifies settings as `fixed` or `remainder`. Computed shares are
rounded to two decimal places for display; scheduling uses exact ratios.
Automatic launches and fork destinations share a persistent weighted schedule,
so separate and concurrent RTR processes honor the same distribution. These
percentages do not cap token usage, session duration, or subscription quota.
Explicit `--profile`, explicit fork destinations, and resumes do not consume an
automatic slot. Existing sessions keep running in their original profiles.

An override is stored as `share_percent = 25` in the profile's TOML table.
`--reset` removes every override for the tool, including disabled profiles, and
restores equal shares. There is no `auto` argument. A 0% profile gets no automatic
launches but remains usable with explicit `--profile`; disabling it also blocks
explicit launches. Disabled profiles keep their override but take no share.

Enabled fixed shares may not exceed 100%. When all enabled profiles have fixed
shares, they must total exactly 100%. For example, a lone enabled profile fixed
at 25% cannot absorb the missing 75%. Automatic selection reports an error;
reset the tool, adjust the percentages, or enable a profile without an override.
Disabling or removing profiles is still allowed if it leaves an incomplete
allocation. `weight` and `ls` display the issue and explicit launches still work.
Re-enabling validates the resulting allocation before changing configuration.

## Startup, Exit Summary, and Resume

Before starting the child, rtr prints one line identifying the tool, selected
profile, and requested model on stderr. Effort appears when explicitly supplied:

```text
rtr: starting claude in profile 'work' · model claude-opus-5-5 · effort xhigh
rtr: starting codex in profile 'personal' · model gpt-5.5 · effort xhigh
rtr: starting agy in profile 'work' · model <model> · effort high
```

The line uses merged tool `args` and command-line overrides, including Codex
`-c model=...` and `-c model_reasoning_effort=...`, and AGY `--model` /
`-model` and `--effort` / `-effort` in spaced or `=` form. It does not inspect layered
native settings or restored session settings; without a model argument it says
`model native default`. Normal launches, resumes, and forks use this summary.

After the child exits and returns the terminal, rtr prints the selected profile
and a profile-bound picker command to stderr:

```text
rtr: codex ran in profile 'personal' — resume: rtr codex -p personal resume
rtr: claude ran in profile 'work' — resume: rtr claude -p work -r
rtr: agy ran in profile 'work' — resume: rtr agy -p work -c
```

Codex uses its `resume` subcommand; Claude uses its `--resume` flag. Both open
the tool's session picker inside the same native profile home that just ran.
AGY uses `-c`, which continues the profile's most recent conversation. A
non-zero child exit appends ` (exit N)` and rtr still returns that exit code.

Interactive stderr uses color. Redirected or otherwise non-TTY stderr emits the
same text without ANSI escapes, as does setting `NO_COLOR` to a non-empty value.
The child keeps stdout, so pipelines such as `rtr codex exec ... | jq` remain
clean.

## Search, Resume, and Fork Conversations

Codex exec runs and subagent threads are hidden from lists and the picker by
default. Add `--include-non-conversations` to `sessions`, `fork`, or `resume` to
show them; exact IDs resolve regardless of this flag. Multi-file Codex threads
appear once, with previews and search following their live history.

`rtr sessions` opens the built-in terminal picker over Claude Code and Codex
history from every configured profile. AGY conversations are not included; see
[AGY Profiles](#agy-profiles).

```bash
rtr sessions
rtr sessions -t codex -p personal
rtr sessions --here --query "release"
```

The interactive picker searches every user/assistant message in each native
transcript plus its title, project directory, native session ID, and first prompt. Tool payloads, reasoning records, and
system/developer instructions are excluded from the dialogue index. The title
is presentation; selection uses an opaque `(tool, profile, native ID)` key.

`Enter` forks in `rtr sessions` and `rtr fork`; it resumes in `rtr resume`.
`Ctrl-F` and `Ctrl-R` choose fork and resume explicitly. With `--to-profile`,
Ctrl-R is unavailable so it cannot discard the destination choice. `Esc` / `Ctrl-C`
cancel without launching. The picker restores normal terminal mode before
handing control to the native CLI.

Rows show the title, relative age, agent/profile, and project as space allows.
The preview sits beside the list on wide terminals and below it in narrow panes. `Tab` /
`Shift-Tab` switch between **Conversation** and **Details**.
Conversation initially reads a bounded tail, then uses the persistent dialogue
index. Without a query, the latest message sits at the bottom. With a query,
it lands on the newest message containing any positive term, with older context
above and all matching terms highlighted. A dim `Match 1/7 · newest first` line
shows your position. Ctrl-N moves to an older match; Ctrl-B returns toward newer
ones. In a long message, the last hit stays in view. Terms still AND across the
whole conversation, so separate messages can satisfy separate terms.

Ctrl-U scrolls up; Ctrl-D continues down through later messages, including those
after the match. Changing selection lands on that conversation's newest match;
clearing the query returns to its latest message. Metadata-only hits show the
latest messages and name the matching title, project, ID, or first-prompt field.
Claude messages typed while the agent is working are included as human dialogue.
Slash-command prompts display and search as `/name args`; local command output
and machine-generated attachments are excluded.
The previous preview stays visible until the replacement arrives. Details
contains full identity, paths, and requested launch
arguments. The action line uses the runner's merged model/effort arguments;
settings not explicitly passed to the native CLI are labeled as native defaults.

| Key | Action |
| --- | --- |
| Up / Down | Select a conversation |
| Ctrl-U / Ctrl-D | Scroll the preview |
| Ctrl-B / Ctrl-N | Newer / older matching message |
| Ctrl-O | Toggle current-directory / all-project scope |
| Ctrl-T / Ctrl-G | Cycle agent / profile filters |
| Ctrl-P | Toggle preview visibility |
| Ctrl-L | Refresh the catalog and transcripts |
| Ctrl-Y | Copy the current action's exact RTR command |
| F1 | Show controls |

These controls work without Alt, which terminal multiplexers often reserve.
The original `Alt-B/N`, `Alt-H`, `Alt-T/A`, `Alt-P`, `Alt-R`, and `Alt-Y`
remain aliases; `Alt-1` selects Conversation, `Alt-2` selects Details, and
`Alt-3` remains an alias for Details. `Ctrl-A` and
`Ctrl-E` retain query start/end editing, and `Ctrl-R` still resumes.

CLI `--tool`, `--profile`, and `--here` initialize these picker filters;
they can be changed inside the picker. An empty query puts current-directory
sessions first, then uses recency. Typed terms AND together, including terms
found in different messages or fields. Dialogue uses case-insensitive substrings,
so `cache timeout` requires both words rather than their scattered letters.
All fields use literal matching, including titles, project paths, IDs, and first
prompts. A hyphen inside a term, such as `session-owner`, is ordinary text.
Complete title hits rank first, other metadata hits next, then dialogue-only
hits; each group uses recency. A leading apostrophe (`'exact`) is accepted as
a no-op for compatibility. `^prefix` and `suffix$`
anchor a short field or an individual message. `!exclude` excludes literal,
case-insensitive occurrences in any searchable field or dialogue message.

Warm opens show the cached list with complete cached dialogue already searchable.
The filesystem is reconciled in the background after the first frame. On a cold
cache, metadata becomes selectable before background indexing finishes; the
indexing counter indicates that dialogue results are still incomplete.
Indexing, matching, and preview reads run outside the terminal event loop.
Selection and preview navigation do not re-run search. The terminal redraws only
for input, results, and resize, and formats only visible rows. Refresh invalidates
preview excerpts and checks the persistent index for changed files. Unreadable transcripts remain selectable
by metadata and are reported in Details. Copy uses `pbcopy` on macOS, or
`wl-copy` / `xclip` on other Unix systems.

The persistent cache lives at `$RTR_STATE_DIR/session-index/`, outside native
homes. Its catalog, incremental per-transcript JSON checkpoints, and mapped
picker snapshot contain metadata and human dialogue, with `0700` directories
and `0600` files. Warm opens use the mapped snapshot in place rather than
deserializing the corpus. Unchanged path/size/mtime/inode
keys reuse projections; growing files resume after their last complete record.
Replaced or truncated files rebuild. Completed shards and large-file checkpoints
survive an interrupted first build. Concurrent pickers publish through advisory
locks and atomic private writes. Missing, unreadable, corrupt, or incompatible
cache entries rebuild automatically. Version 5 removes old shards and rebuilds
the cache once to prepare the mapped snapshot. The first physical Codex header
still owns identity and visibility; replayed ancestor headers do not replace it. You can delete this disposable directory
to rebuild it; it contains conversation text. `--list` and `--json` use the same
catalog and wait for fresh metadata without loading unchanged dialogue. Exact
ID opens retain their direct filename lookup. Native homes are never written by
indexing.

The picker no longer shells out to fzf; `RTR_FZF` is no longer used.

Use the non-interactive forms for scripts and direct links:

```bash
rtr sessions -l
rtr sessions -j
rtr resume <session-id-or-exact-name>
rtr fork <session-id-or-exact-name>
rtr fork <session-id> -t claude -p work -- --model opus
rtr fork <session-id> -t codex -p work -d personal
```

An exact ID is resolved by filename without building the catalog. Exact native
names still use the catalog. An ambiguous match opens the picker. A missing UUID
prints the ID and searched homes, then opens an empty current-directory picker;
without a terminal it exits nonzero. If the ID exists in `~/.claude` or `~/.codex`,
the message explains that it was started outside rtr. Importing those sessions is
not supported. `--tool`, `--profile`, and `--here`
filter discovery; arguments after `--` are appended to the native resume/fork
invocation.

Forks select the next enabled destination other than the source, honoring the
relative shares among eligible destinations. `--profile` filters the **source**; optional `--to-profile`
chooses an enabled **destination** without advancing that cursor. With only the
source usable, the fork stays there and prints an explanation. If all other
enabled profiles have zero share, forks rotate equally among those alternatives.
The existing Herdr menu commands inherit this behavior without a destination prompt.

RTR maps resumes and forks within the same profile to the native protocol:

| Tool | Resume | Fork |
| --- | --- | --- |
| Codex | `codex resume <id>` | `codex fork <id>` |
| Claude Code | `claude --resume <id>` | `claude --resume <id> --fork-session` |

For another destination profile, RTR copies the native conversation under a fresh
ID and runs the destination's native resume command. Codex copies legacy history
or materializes paginated inherited prefixes and the active segment into one
independent rollout. A `history_base` references a physical rollout ID, which
may belong to the same thread or another thread. Segments without a base replace
all earlier history. Written rollout paths use local time, matching Codex. Claude
copies the project transcript and session companions, including tool results and
subagent history. Referenced assets in supported native stores are relocated.
Missing dependencies, symlinks, malformed records, and unsupported Codex history
modes fail the transfer. Claude subagent parent context must resolve within the
copied main history; external parent context fails before publication. An
unfinished final JSONL record is omitted; an active
Codex turn is marked interrupted in the copy.

Claude titles follow native precedence: `agent-name`, `custom-title` (written by
`/rename`), then `ai-title`. Copies keep titles but drop `session-owner` account
and organization attribution so the destination tool records its own account.

Copies preserve conversation history, including tool results and compaction
records. They do not move project files, credentials, settings, running processes,
queued work, or Claude file-rewind checkpoints. Destination startup synchronization
and configured launch defaults still apply; native arguments after `--` can
override model/effort, but cannot redirect the chosen session or remote server.

Resume always uses the source's isolated home, even when disabled or configured
for bypass, without changing rotation. Disabled profiles can supply fork history,
but destinations must be enabled. Forks always use the selected isolated home,
including normally bypassed destinations. Neither operation edits those flags.

Source-picker cancellation and failures before destination preparation consume no
rotation slot. Once the destination is prepared, a copy or launch failure consumes
that slot. A published copy is retained even if authentication or launch fails;
RTR prints its exact destination-bound resume command before launching it.

Use `rtr sessions --here` to browse all conversations for the exact current
directory. The picker offers the same search, previews, and fork/resume actions
as the all-directory view. Add `--list` or `--json` for noninteractive output:

```bash
rtr sessions --here
rtr sessions --here -l
rtr sessions --here -j
```

RTR reads Claude's top-level project JSONL transcripts (excluding nested
subagent logs), Claude native `agent-name` / `custom-title` / `ai-title` records, active and
archived Codex rollout metadata, `history.jsonl`, and `session_index.jsonl`. It
does not depend on `usage.jsonl`. Malformed or incomplete sessions are isolated
as diagnostics so one damaged transcript cannot hide other profiles.

Catalogs share the persistent index. Unchanged metadata is reused without loading
dialogue for `--list`, `--json`, and native-name opens; missing or changed files
refresh the shared projection. Exact IDs keep their direct filename lookup.

Rename the active conversation with the native `/rename` command in Claude Code
or Codex. The next catalog scan reflects that native name; RTR deliberately has
no parallel rename store to drift out of sync.

## Disable and Re-enable a Profile

```bash
rtr disable codex personal
rtr enable codex personal
```

Disabling flips only `enabled = false` in config.toml, preserving hand-written
comments. The profile's native home, sign-in, skills, usage history, and the
stored share stay untouched. The next automatic selection reconciles any change
to the allocation; re-enabling validates the profile's retained share.
Disabled profiles are skipped by rotation and rejected by `--profile`.

Both commands are idempotent: repeating one reports the current state and
succeeds. Disabling the last enabled profile is allowed — launches fail with
"no enabled profiles" until one is re-enabled. Toggles serialize under the
same config lock as `rtr add`, so concurrent updates are never lost.

## Bypass a Profile

When an isolated profile home is corrupt or cannot authenticate, keep that lane
available while launching the real CLI with its default home:

```bash
rtr bypass codex personal
rtr codex -p personal
rtr unbypass codex personal
```

Bypass persists `bypass = true` on that profile. The profile remains eligible
for forced selection and automatic rotation; `enabled` still controls whether
it may be selected. A disabled, bypassed profile takes effect after it is
enabled again.

On a bypassed run, rtr removes inherited `CODEX_HOME`, `CLAUDE_CONFIG_DIR`,
`CLAUDE_SECURESTORAGE_CONFIG_DIR`, and `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` values
owned by the selected tool, and passes no `--app_data_dir` to AGY. It does not
create the isolated profile home, run startup synchronization in either the
isolated or default home, or run the AGY build guard. The real CLI then owns its
normal behavior in `~/.codex`, `~/.claude`, or `~/.gemini/antigravity-cli`. Every bypassed launch prints a stderr banner with the
profile, effect, and `rtr unbypass` command; `ls`, `show`, and `status` also
mark it.

Both commands are idempotent and use the same locked, comment-preserving config
edit path as enable and disable. `rtr fix` intentionally ignores bypass because
it repairs the isolated home, and tells you when bypass remains enabled.

## Startup synchronization

Configure any number of file or directory mappings at the tool level:

```toml
[tools.codex]
command = ["codex"]
copy = [
  { source = "~/.skills", destination = "skills" },
  { source = "shared/AGENTS.md", destination = "AGENTS.md" },
]
```

Each non-bypassed isolated launch applies the same mappings to the selected
Codex, Claude, or AGY profile home before starting the child. A source directory's
contents replace the destination directory; a source file or symlink replaces
the destination path. Existing destination entries not present in a source
directory are removed. Relative source paths use `RTR_CONFIG_DIR`; relative
destinations use the selected profile home. `~/...` means the real user home on
the source side and the isolated profile home on the destination side.

rtr rejects missing or unsupported sources, destinations outside the profile
home, and overlapping sources or destinations before it copies anything or
launches the child. It stages every mapping first, then atomically replaces each
destination under one per-profile lock. A staging failure leaves all existing
destinations unchanged; an install failure rolls the whole mapping set back.
Bypassed launches skip synchronization entirely.

Set `copy = []` to opt out. When `copy` is omitted, rtr retains its original
skills-only behavior for existing configs:

Each isolated launch refreshes `<native-home>/skills` from the tool's source.
Bypassed launches skip this refresh.

Defaults:

| Tool | Source | Destination |
|---|---|---|
| Claude | `~/.claude/skills` | `$CLAUDE_CONFIG_DIR/skills` |
| Codex | `~/.codex/skills` | `$CODEX_HOME/skills` |
| AGY | None | None |

AGY has no default skills refresh and rejects `skills_source`: with `HOME`
unchanged it finds `~/.gemini/config/skills` and `~/.agents/skills` itself. Use
`copy` for files that belong in each AGY profile home.

Override the legacy skills source per tool:

```toml
[tools.codex]
command = ["codex"]
skills_source = "~/shared/codex-skills"
```

Relative paths resolve from `RTR_CONFIG_DIR`. The refresh is locked and uses a
temporary sibling directory, so concurrent launches cannot expose a partial
skills tree. `skills_source` and `copy` cannot be configured together.

Codex keeps the real `HOME`, so `$HOME/.agents/skills`, repository
`.agents/skills`, and admin roots remain natively discoverable. rtr skips a
configured source already inside the canonical user root. Otherwise it bridges
the configured source or a distinct legacy `~/.codex/skills`, excluding source
`.system` and preserving the profile's Codex-owned `.system` cache.

External relative skill symlinks are rebased so they stay usable after copying
into a profile home. Internal and dangling relative links stay verbatim.

## AGY Profiles

rtr runs AGY (the Antigravity CLI, executable `agy`) with one isolated home and
one Google sign-in per profile, like Claude Code and Codex profiles:

```bash
rtr add agy work          # create the home, start agy, sign in
rtr add agy personal
rtr agy -p work           # run as the work account
rtr agy                   # rotate between enabled AGY profiles
```

`rtr init` writes `[tools.agy]` only into a new config. An existing config needs
it added before `rtr add agy <name>`, for example with `rtr config edit`:

```toml
[tools.agy]
command = ["agy"]
```

Sandbox probes on AGY 1.5.22 and 1.5.23 for macOS arm64 confirmed alternate
app-data placement and reading the Google sign-in token file in forced file
mode. The other AGY behavior described below was verified on 1.5.22.
The switches rtr uses are undocumented and absent from `agy --help`, the
[CLI reference](https://antigravity.google/docs/cli/reference.md), and the
changelog, and an AGY update could change them.

### Supported builds

Isolated AGY profiles work only with a build in rtr's built-in list of verified
builds (`AGY_VERIFIED_BUILDS` in `src/tool_specs.rs`).

| Build | SHA-256 |
|---|---|
| AGY 1.5.22 (macOS arm64) | `3c7890dbe3ecd9311ff89a0b68d82acc3438d4cdd1990e5c178b412e5ed0f90d` |
| AGY 1.5.23 (macOS arm64) | `11b89f933b5657a42eb487f3ba20ede6520441989d89776a4a30a41ceb4b7744` |

Any other executable is refused before anything is created or started: another
AGY version, another platform's build, a wrapper script, or a modified file.
After AGY updates itself, isolated launches are refused until the new build is
verified ([Verify a new AGY build](#verify-a-new-agy-build)) and added to the
list. Until then, `rtr bypass agy <name>` runs normal AGY with its default home
and keychain sign-in, and the profile's own sign-in file is not used.

### How rtr isolates a profile

rtr starts:

```text
<command[0]> --app_data_dir=<profile home relative to ~/.gemini> <command[1..]> <configured args> <your args>
```

with `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true` in the child environment. The flag
goes directly after the executable, before any other `command` entries, so
nothing in `command` can stop AGY from parsing it.

- `--app_data_dir` moves AGY's app-data directory (`settings.json`,
  conversations, history, logs) to the profile home
  `$RTR_STATE_DIR/homes/agy/<profile>`. AGY rejects absolute values, so rtr
  passes the home relative to `~/.gemini`, using `..` segments when the home is
  outside it. Symlinks in the profile home path are resolved first, and a
  profile home that is `~/.gemini` itself is refused.
- The variable makes AGY read, write, and remove its Google sign-in token only
  at `<profile home>/antigravity-oauth-token`, never in the OS keyring. The
  profile home is `0700`. rtr does not read, copy, or write that token.
- `HOME` is not changed, so git, ssh, and gh keep working for commands the
  agent runs.
- Other environment variables pass through unchanged. `GEMINI_API_KEY` or
  `AGY_ADC_AUTH` set in your shell applies to every AGY profile and takes the
  place of that profile's Google sign-in wherever AGY honours it.

### Build guard

A build that silently ignored the variable would use the shared keyring sign-in
without any visible change. So on every isolated AGY launch, including `add`
and `fix`, rtr resolves the file named first in `[tools.agy].command`, computes
its SHA-256, and requires the digest to equal a [supported build](#supported-builds).
rtr reads the file and never runs it. There is no cached verdict or state file:
the file is hashed on each isolated launch, which took about 0.1 seconds for
the roughly 230 MB AGY 1.5.22 executable on an Apple silicon Mac with the file
already cached.

rtr then starts the child from the exact file it hashed (`argv[0]` stays the
configured name), so `PATH`, the working directory, or a retargeted symlink
cannot swap the executable between the check and the launch.

Put the real `agy` executable first in `command`; a wrapper script has a
different digest and is refused. rtr also fails closed when it cannot resolve
`command[0]` to an executable regular file: not found, `PATH` unset, a
directory, or a FIFO, or when the file cannot be read. Every refusal happens
before anything is created or started and gives the `rtr bypass agy <name>`
command. For a build that is not on the list, the message names the
executable's path and the first 12 hex characters of its digest, lists the
supported builds, and points to this section. When `rtr add agy <name>` is refused, `config.toml`
is left unchanged.

AGY lets the last `--app_data_dir` win, so on an isolated launch rtr refuses
`--app_data_dir` (or `-app_data_dir`) anywhere in `command[1..]` or the
arguments, including after `--`.

After the sign-in run of `rtr add agy` and `rtr fix agy`, rtr warns if
`<home>/antigravity-oauth-token` is missing. Treat it as a secondary signal: an
API-key sign-in never writes the file, and an old file can remain from an
earlier sign-in. If you signed in with Google and see the warning, check
`agy --version` before relying on the profile.

### Verify a new AGY build

A build becomes supported only after it passes the verification script and its
digest is added to `AGY_VERIFIED_BUILDS`:

```bash
scripts/verify-agy-build.sh                  # agy on PATH
scripts/verify-agy-build.sh /path/to/agy
```

The script needs macOS `sandbox-exec`. It copies the executable into a scratch
directory and hashes and runs only that copy, so the printed digest is the file
that was exercised. The copy runs only inside a sandbox with a throwaway `HOME`:
no IP network beyond loopback, no keychain tool or security services, no
`launchctl`, and no writes under your real home. It makes three runs:

| Run | AGY must |
|---|---|
| Isolated (`--app_data_dir` and the variable) | log the given directory as its app data dir, report forced file token storage, make no keyring attempt, write its state there, create no default app dir, and ask for authentication |
| Credential file | fail to parse a planted `antigravity-oauth-token` in that directory (so that file is what it reads), make no keyring attempt, and leave the file in place |
| Control (no switches) | use the default app dir, not force file storage, and attempt the keyring, which shows the checks can tell the difference |

On success it prints the `VerifiedBuild { sha256, label }` entry to add to
`AGY_VERIFIED_BUILDS` in `src/tool_specs.rs`; then rebuild and reinstall rtr
(`make install`). On any failure it says the build is not verified and exits 1;
keep using `rtr bypass` for that build. It ends every process it started and
checks that none is left.

The script never signs in, so what AGY does with a real token stays unverified.
The digest covers the `agy` executable only. Helper programs AGY places in its
app-data directory (`bin/agentapi`, `bin/webm_encoder` in 1.5.22) are outside
it; in an isolated profile the verified executable creates them inside the
profile home.

### Bypass

`rtr bypass agy <name>` runs plain `agy` with your configured and typed
arguments, no `--app_data_dir`, and `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` removed.
A bypassed AGY profile, and plain `agy`, use AGY's default home and its keychain
item: a shared sign-in for launches under the same macOS login.

### What is not verified

A live Google sign-in round trip in file mode has not been verified by rtr's
tests; it needs a real account. Your first `rtr add agy <name>` is that test.
Background AGY services started from a profile (`agy remote-control`) were not
checked.

### What stays shared

These are shared by every AGY profile under the same macOS login:

- `~/.gemini/config/` (skills, plugins, MCP servers, rules, projects);
- plugin and MCP-server sign-ins (keychain service `antigravity.plugins`, plus
  `~/Library/Application Support/antigravity/credential-user-scope`);
- an API key saved through AGY's Gemini-API-key sign-in;
- `GEMINI_API_KEY` or `AGY_ADC_AUTH` set in the shell that runs rtr.

Running two profiles with different accounts at once can make plugin sign-ins
flip between users.

### Quota and conversations

rtr records AGY runs without quota-aware account rotation. Rotation and
`rtr weight` work across AGY profiles, but rtr cannot read AGY's usage limits:

- automatic selection never skips an exhausted AGY account;
- `rtr ls` shows `-` in the AGY usage columns;
- AGY never causes exit 75, except when no AGY profile is enabled.

Disable an exhausted profile by hand with `rtr disable agy <name>` and enable it
again after its reset.

`rtr sessions`, `resume`, `fork`, and `session` do not cover AGY; `-t` still
accepts only `claude` or `codex`. Continue or resume inside one profile through
AGY itself:

```bash
rtr agy -p work -c          # continue the most recent conversation
rtr agy -p work -r <id>     # resume a conversation by ID
```

The exit summary prints `resume: rtr agy -p <name> -c`.

### Settings and skills

Each AGY profile starts with AGY's default settings. A `copy` mapping can seed
files into each profile home on every isolated launch:

```toml
[tools.agy]
command = ["agy"]
copy = [
  { source = "~/.gemini/antigravity-cli/settings.json", destination = "settings.json" },
]
```

`skills_source` is rejected for `agy`, and there is no default skills refresh:
AGY finds `~/.gemini/config/skills` and `~/.agents/skills` itself.

### Arguments

AGY's own `-p` means `--print <prompt>`. rtr owns `-p` / `--profile` before
`--`, so pass AGY's after it:

```bash
rtr agy -p work -- -p "summarize this repo"
```

When AGY options repeat across `[tools.agy].args` and the command line, the
rightmost of `--model` / `-model`, `--effort` / `-effort`, `--mode` / `-mode`
(spaced or `=` form) and the bare `--dangerously-skip-permissions` wins, and rtr
removes earlier duplicates before launching AGY. Merging stops recognizing
options at `--`; arguments after it pass to AGY as written.

### Compatibility

`rtr paths -j` lists AGY profiles with an empty `home_env` and a `home_flag` of
`"--app_data_dir"`; Claude and Codex records are unchanged. A `config.toml` containing `[tools.agy]` is
rejected by rtr builds older than AGY support ("unsupported subscription tool"),
so update every machine that shares the config.

## Inspect Profiles and Usage

```bash
rtr ls
rtr ls -a
rtr show codex personal
rtr status
rtr status codex
```

`ls` shows agent, profile, enabled/disabled state, isolated/bypassed home policy,
automatic `SHARE`, recorded runs, and failed exits in one table. Shares describe
current policy; run counts also include explicit launches and resumes.
Counts cover the current local day
by default; `--all` includes all-time usage. The default view ends with a tip
about `--all`. Configured profiles without usage show zero. Usage for removed
profiles appears in a separate section, including when the config file no longer
exists. `FAILED` means a non-zero or unavailable child exit; it does not measure
tokens, subscription quota, or authentication health. An unreadable usage log
leaves profile state visible with unknown counts (`-`) and an explanation on
stderr.

`ls` and `status` mark bypassed profiles, while `show` includes the bypass flag,
its effect, and the isolated native-home environment variable and resolved path.
`status` prints every configured profile beside its resolved isolated native-home
directory, including disabled profiles, without creating missing homes.

`ls`, `weight`, `paths`, and `config` share `--color=auto|always|never`. Automatic color is
enabled only when stdout is a terminal, `TERM` is not `dumb`, and `NO_COLOR` is
unset or empty. An explicit `always` or `never` overrides that automatic policy.
These options belong to the inspection commands; native agent arguments keep
their existing passthrough behavior.

```bash
rtr ls --color=always
rtr paths --color=never
rtr config --color=auto
```

Piped or redirected output is plain by default. `paths --json` is always plain,
even with `--color=always`. Config output remains only the exact path, including
its original Unix filename bytes; color adds styling without labels or shortening.

## Discover Profile Homes

Inspect the rtr-managed isolated homes for every configured profile:

```bash
rtr paths
```

The human output groups profiles by agent and names the native-home environment
variable once per group. Each row shows the profile and full isolated-home path;
disabled, bypassed, and missing homes are annotated. Path prefixes are dimmed and
the final directory name is cyan. These are the managed isolated homes, including
for profiles whose ordinary launches are bypassed. Human output is presentation
text and should not be parsed by scripts.

Use the versioned JSON contract for local integrations such as `tokens`:

```bash
rtr paths -j
```

Version 1 has this shape:

```json
{
  "version": 1,
  "profiles": [
    {
      "tool": "codex",
      "profile": "example",
      "home_env": "CODEX_HOME",
      "home": "/path/to/rtr/state/homes/codex/example",
      "enabled": true,
      "bypass": false,
      "exists": true
    }
  ]
}
```

AGY has no home variable. Its records set `home_env` to `""` and add a
`home_flag` field naming the flag rtr passes:

```json
{"tool": "agy", "profile": "work", "home_env": "", "home_flag": "--app_data_dir",
 "home": "/path/to/rtr/state/homes/agy/work", "enabled": true, "bypass": false,
 "exists": true}
```

`home` is still the absolute profile home; rtr passes it to AGY relative to
`~/.gemini`. Claude and Codex records are unchanged and have no `home_flag`.
Consumers that select a home by `home_env` should check `home_flag` too.

The array includes all configured Claude, Codex, and AGY profiles in deterministic
tool/profile order, including profiles that are disabled, bypassed, or whose
isolated home does not exist yet. `home` always names the isolated historical
data location. When `bypass` is true, current launches use the tool's default
home instead, while older usage may remain in the reported isolated home.

Discovery is read-only: it does not create a missing home, run startup
synchronization, or inspect credentials, commands, sessions, or their contents.
The JSON v1 field names are the compatibility contract; consumers should reject
versions they do not understand rather than fall back to parsing human output.

## Environment Overrides

```bash
RTR_CONFIG_DIR=/tmp/rtr-config \
RTR_STATE_DIR=/tmp/rtr-state \
rtr codex -p personal
```

The defaults are:

- Config: `~/.config/rtr`
- State, native homes, and usage: `~/.local/state/rtr`

AGY profile launches also set `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true` for the
child; bypassed launches remove it. `HOME` is never changed.

## Files

| Path | Purpose |
|---|---|
| `~/.config/rtr/config.toml` | Tool and profile configuration |
| `~/.local/state/rtr/homes/<tool>/<profile>/` | Isolated native tool home |
| `~/.local/state/rtr/state.toml` | Equal-rotation cursors and weighted scheduling progress |
| `~/.local/state/rtr/usage.jsonl` | Per-launch tool, profile, timestamp, exit code, and bypass marker when active |
| `~/.local/state/rtr/homes/agy/<profile>/antigravity-oauth-token` | AGY's Google sign-in token, written and read by AGY only |

## Errors

- Missing config points to `rtr init`.
- Unknown, missing, or disabled profiles fail before child launch.
- `fix` rejects unknown profiles with the matching `rtr add` command.
- `rm` rejects unknown profiles before prompting or deleting anything.
- `config edit` requires `$VISUAL` or `$EDITOR` and returns the editor's status.
- Missing configured skills sources fail without replacing existing skills.
- An unknown config or state field fails parsing.
- Child spawn failures name the configured executable and record an event with
  no exit code.
- An AGY `command[0]` that cannot be resolved to an executable regular file, or
  whose SHA-256 is not a supported build (including a wrapper script, another
  AGY version, or a modified file), is refused before an isolated launch with a
  pointer to `rtr bypass agy <name>`. A refused `rtr add agy` leaves
  `config.toml` unchanged.
- `--app_data_dir` in `command[1..]` or the arguments of an isolated AGY launch
  is refused, including after `--`.
- A profile home that resolves to `~/.gemini` itself is refused.
- `skills_source` under `[tools.agy]` is rejected with a pointer to `copy`.
- rtr builds older than AGY support reject a config containing `[tools.agy]`
  with "unsupported subscription tool".


## Usage limits and watchdogs

`rtr session ID [-t claude|codex] [-p NAME] -j` never opens a
picker. It exits 0 with the following v1 object; unknown, ambiguous, and
outside-RTR IDs exit 1 with one stderr line. Nullable fields remain present.

```json
{"schema_version":1,"tool":"claude","profile":"work","id":"example-id",
 "cwd":"/project","model":"claude-opus-5-5","effort":"high",
 "limit":{"kind":"weekly","at":"2026-11-11T17:00:00Z",
          "resets_at":"2026-11-14T20:00:00Z","active":true,"message":"display text"}}
```

`limit` is null unless the newest turn ended on a usage limit written in this
profile. `model` and `effort` are null if unavailable. `resets_at` can be null;
unknown resets keep the session signal active, while profile avoidance expires
after 15 minutes from the error timestamp. Known resets become inactive when
they pass. `kind` and `message` are human labels,
not branching keys. Claude uses `apiError=usage_limit_reached` regardless of its
native window name. Codex uses a terminal `usage_limit_exceeded`, a saturated
`codex` rate-limit window from that same turn, or the error's local-time date /
time as a fallback. Older turns' windows never supply a reset.

`rtr fork ID --no-picker -n -j` exits 0 with:

```json
{"schema_version":1,"destination":{"tool":"claude","profile":"personal"},
 "in_place":false,"model":"claude-opus-5-5","effort":"high"}
```

If every enabled profile is limited, it exits 75 with:

```json
{"schema_version":1,"destination":null,
 "earliest_reset":"2026-11-14T20:00:00Z",
 "limited":[{"profile":"work","until":"2026-11-14T20:00:00Z"}]}
```

No enabled profile also returns 75, with a null earliest reset. Dry runs write
no quota, rotation, transfer, or usage state. They are advice, not reservations.
Automatic forks preserve configured relative shares among usable destinations,
avoid their source while another is usable, and fork in place if only their
source is usable. Automatic tool launches also exit 75 without consuming a slot
when there is no usable destination. Explicit destinations and exact-profile resumes warn and obey limits. Resume
warnings inspect quota without changing profile policy, rotation, or persisted
observations.

Run the real move without pinning the dry run's destination:

```sh
rtr fork ID -t claude --no-picker --report /tmp/move.json -- --effort high
```

`--report PATH` first removes any previous report at PATH. After preparation
and copying, before child startup, it atomically publishes a private JSON file:

```json
{"schema_version":1,"source":{"tool":"claude","profile":"work","id":"old-id"},
 "destination":{"tool":"claude","profile":"personal"},"in_place":false,
 "id":"fresh-id","model":"claude-opus-5-5","effort":"high"}
```

Native in-place forks report `id: null`. Exit 75 writes the same failure object
as a dry run. Other preparation failures leave no report. The report describes
preparation, not child success: it survives a child spawn or execution failure.
`--no-picker` fails wherever interactive selection would otherwise be needed.

Fork/resume model and effort precedence is explicit native argv after `--`,
then the transcript's last real settings, then `[tools.TOOL] args`. Synthetic
Claude errors cannot replace model settings. A readable nonempty Codex model
cache rejects obsolete inherited models and falls back to the configured model;
explicit overrides always win. Service tier is not restored.

The lookup and destination preflight learn limits. Preflight reads bounded
tails of the four most recently written top-level transcripts in a tentative
destination, choosing again if it is exhausted. If no remembered profile is
usable, it also checks blocked profiles for recovery before returning 75. A successful turn newer than a remembered limit clears the hold;
manual `rtr clear-limit TOOL NAME` also records a watermark so old
tails do not restore it. `rtr ls` shows remembered active holds in STATE; disabled profiles show both
`disabled` and their temporary limit. Human-readable reset times use local time
in a compact `Nov 14 12:00` format. Session-list dates also use local time.
All JSON timestamps, including session lookup, dry runs, and reports, remain UTC.

`quota.json` and `fork-origins.json` under `$RTR_STATE_DIR` use independent
advisory locks and atomic 0600 writes. Legacy `state.toml` is unchanged. New
transfers record the exact inherited byte count before publishing the copied
transcript. Older copies use filesystem birth time: errors predating the file
are inherited. This fallback depends on birth-time support and preserved file
creation history; without it, RTR conservatively avoids attributing undated
legacy records. Session inspection uses 64 KiB reverse blocks, reading older blocks only
until the newest turn and its latest settings are resolved, plus a bounded
head for cwd. Native homes are read-only during inspection.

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
