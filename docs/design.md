# Design

## Goal

rtr launches Claude Code, Codex, and AGY with complete, isolated subscription state
while keeping the underlying CLIs in charge of authentication, settings,
sessions, terminal behavior, and runtime arguments.

## Native Homes Are the Identity Boundary

One subscription profile owns one native tool home:

- Codex: `CODEX_HOME=<state>/homes/codex/<profile>`
- Claude: `CLAUDE_CONFIG_DIR=<state>/homes/claude/<profile>`
- Claude secure storage: `CLAUDE_SECURESTORAGE_CONFIG_DIR=<same profile home>`
- AGY: `--app_data_dir=<state>/homes/agy/<profile>`, passed relative to
  `~/.gemini` directly after the executable, plus
  `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`

This boundary includes more than an access token. It keeps refresh state,
account metadata, tool settings, sessions, and tool-owned files together. rtr
does not modify or copy those files; conversation discovery reads their native
metadata and leaves ownership with the tool.

Claude's config directory owns user settings, app state, session history,
plugins, and side-by-side account context. Claude Code 2.1.205 also lets the
secure-storage path qualify the macOS Keychain service, so rtr pins both Claude
variables to the selected native boundary without accessing credentials.

AGY documents no home variable and by default keeps its Google sign-in in one
macOS keychain item shared by every launch under the same login. Two
undocumented switches move its app data and its sign-in token into the profile
home, so an AGY profile is the same shape as a Codex home holding `auth.json`.
The boundary is narrower than Claude's or Codex's: `~/.gemini/config/`, plugin
and MCP-server sign-ins, a saved Gemini API key, and `GEMINI_API_KEY` or
`AGY_ADC_AUTH` in the inherited environment stay shared (see
[Verified AGY Contract](#verified-agy-contract)). Overriding `HOME` was rejected
because it would not separate the keychain item and would break git, ssh, and gh
for commands the agent runs.

`tool_specs::NativeHome` is the seam. Claude and Codex are `Env` homes; AGY is a
`RelativeFlag` home that adds a flag after `command[0]` and fixed variables. The
runner turns either into one `NativeLaunch` (environment, home flag, and for AGY
the verified executable), so
selection, weights, enable/disable, bypass, `rm`, `paths`, and usage stay
tool-agnostic.

## Launch Flow

1. Load strict tool and profile configuration.
2. Resolve an explicit profile or choose the next enabled profile.
3. Create and validate its owner-only native home.
4. Refresh the tool's skills into that home under a lock.
5. Persist the automatic cursor only after preparation succeeds.
6. Spawn the configured command with the native-home variable and runtime args.
7. Map the child status to a shell exit code and append a usage event.

`rtr add` first serializes a duplicate check and profile-table update under the
config lock, then enters the same launch flow with the new profile forced for
the sign-in run. Duplicate adds do not touch the existing home or skills.

`rtr fix` validates an existing profile, removes only its recognized stale
credential lock, and enters the same preparation and child-execution flow
without profile selection. This lets even a disabled profile re-authenticate in
place while leaving its settings, sessions, and rotation cursor unchanged.

`rtr rm` validates and confirms the exact encoded native-home path before
mutation. It removes only that profile's TOML table with a lossless editor under
the config lock, then recursively deletes that one real directory. Config-first
ordering favors recoverable orphaned files over credential loss if deletion
fails.

Forced selection does not update automatic rotation. A spawn error still emits
a usage event with no exit code, making failed launch attempts visible without
inventing a child result.

## Native Conversation Operations

RTR treats a conversation as `(tool, profile, native session ID)`. Names and
generated titles are native mutable presentation metadata: Codex owns names in
`session_index.jsonl`, while Claude uses `agent-name`, `custom-title`, then `ai-title` in display-priority order.
Users rename the active conversation with each CLI's `/rename`; RTR does not
create another name store.

Exact ID opens search filenames in the allowed homes and read only matching
histories (plus Codex's small native name index). Native-name selectors still
need the catalog. Missing UUIDs report scope and default-home matches, then
fall back to an empty current-directory picker or a nonzero nonterminal exit.

Discovery translates both native stores into one catalog while preserving the
owning profile. Codex exec and subagent histories are hidden unless explicitly
included, but exact ID lookup includes them. Catalogs reuse persistent summaries
and give new files bounded metadata projections before background indexing. The
first physical Codex header owns identity and visibility; later replayed ancestor
headers never replace it. Claude top-level transcripts retain their native cwd,
prompt, and title fold; nested subagent transcripts are excluded.

Resume uses the native command in the exact original isolated home. Disabled and
normally bypassed source profiles remain recoverable without changing rotation.
Fork excludes the source from enabled-profile selection and allocates credit
according to the remaining profiles' original relative shares;
optional `--to-profile` forces an enabled destination without moving the cursor.
A sole enabled source forks in place with an explanation. If only zero-share
alternatives remain, forks rotate equally among them.
`--profile` continues to select the source. The recorded cwd is restored when it
still exists, and forks always use isolated homes despite ordinary bypass policy.

Same-profile forks use native `codex fork` or Claude `--resume --fork-session`.
Cross-profile forks copy native history with a fresh ID, then resume that ID in
the destination. Codex paginated parent prefixes become one independent rollout;
Claude retains message UUID links and copies session companions, but drops
`session-owner` records rather than attributing the destination session to the
source account. It does not invent account identifiers. Native CLIs own
replay and index rebuilding. Credentials and settings stay in their owning homes;
queued work, account bridge ownership, and Claude file-rewind state are excluded.

Automatic selection and destination preparation hold the normal state lock, then
commit the cursor before bulk copying. Later failure consumes the reserved slot;
rolling it back could undo a concurrent launch. Private staging and exclusive
publication prevent overwriting existing sessions. Assets publish before the
transcript, and only unpublished operation-owned files are removed on failure.
After publication the new session is retained even if its native launch fails.

The built-in terminal picker separates rendered rows, searchable text, and the
encoded identity returned on selection. A persistent RTR-owned catalog and per-file dialogue shards
reuse unchanged transcripts and checkpoint append offsets. Parallel workers
project changed files and search literal terms across human dialogue and
metadata. The terminal formats visible rows only and paints when state changes;
selection and preview requests never change the search revision. Refresh generations and query
revisions prevent stale background results from changing what Enter opens.

Codex thread IDs and rollout IDs are distinct after a revert. The newest segment
supersedes the original, with active storage preferred to archived duplicates;
segment filename time orders successive reverts. Preferring a segment also
repairs historical RTR UTC filenames that sort after newer native local-time
segments. `history_base.thread_id` identifies one immutable rollout, not the
current rollout of that thread; its byte and ordinal limits apply to that file.
An absent base stops ancestry. Catalog time, preview, search and copy share this
lineage rule. SQLite is used only as an external verification oracle, never at
runtime. New copies use Codex's local-time directories and filenames.

Conversation, Matches, and Details previews keep recent context, matching old
passages, and launch settings separate. Conversation content is bottom anchored;
its scroll state measures distance from the bottom, pages into older indexed
messages, and resets with selection. Explicit model and effort descriptions
reuse the runner's argument merging; unknown native defaults remain unknown.
Enter follows the invoking command, and Ctrl-F / Ctrl-R select an explicit mode.
A terminal guard restores normal input and screen state before native launch.

## Terminal Ownership

The child inherits stdin, stdout, and stderr. This preserves full-screen TUI
behavior, prompts, and output formatting. While waiting, rtr catches common
Unix terminal signals and forwards them to the direct child so it can finish
and produce a real status before usage is recorded. rtr also sets
`kill_on_drop` for cancellation paths.

## Skills Refresh

The selected home receives a fresh `skills` tree on every launch. rtr copies to
a temporary sibling, replaces the destination only after a complete copy, and
serializes concurrent refreshes with a profile-local lock.

An explicit missing source is an error and leaves the previous tree intact. A
missing default source removes a stale destination because the user's global
tool home is the source of truth for default skills.

Claude supports symlinked skill directories. External relative links are
rebased to remain valid from the copied profile tree without resolving later
alias changes. Internal and dangling relative links stay verbatim. Codex links
use the same relocation policy.

Codex keeps `HOME` and the working directory, so native personal, repository,
and admin skill roots remain discoverable. rtr copies only a distinct legacy or
configured root into `$CODEX_HOME/skills`, excludes source `.system`, preserves
Codex's generated `.system` cache, and rolls back if staged installation fails.

## Verified Claude Code Contract

- [Environment variables](https://code.claude.com/docs/en/env-vars) documents
  `CLAUDE_CONFIG_DIR` as the override for user settings, session history,
  plugins, and non-macOS credential files.
- [The `.claude` directory](https://code.claude.com/docs/en/claude-directory)
  separates user state from project `.claude/*` state.
- [Skills](https://code.claude.com/docs/en/slash-commands) documents personal
  skills and symlinked skill-directory support.
- [Authentication](https://code.claude.com/docs/en/team) documents macOS
  Keychain storage and config-directory credential files on Linux and Windows.

## Verified AGY Contract

**Documented by Google.** The
[CLI reference](https://antigravity.google/docs/cli/reference.md) names
`~/.gemini/antigravity-cli/settings.json` and says sign-out purges tokens from
the secure keyring. `agy --help` documents `--model`, `--effort`, `--mode`,
`--dangerously-skip-permissions`, `-c/--continue`, `-r/--resume <id>`, and
`-p/--print <prompt>`. Nothing documented relocates AGY's state or selects an
account.

**Verified by rtr on AGY 1.5.22 (macOS arm64)**, by probing that exact binary
in a sandbox with a throwaway `HOME` and no outside network. The full set of
checks below applies to 1.5.22:

- `--app_data_dir=<relative path>` is a defined flag. It moves the whole app-data
  directory (settings, conversations, history, logs) to `~/.gemini/<path>`.
  Absolute values are rejected; `..` is accepted, so the directory can sit under
  `$RTR_STATE_DIR`. Repeats are accepted and the last one wins.
- `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true` makes AGY load, save, update, and
  remove its Google sign-in token only at
  `<app data dir>/antigravity-oauth-token`, with no keyring attempt. AGY logs
  `Using file-based token storage because AGY_CLI_FORCE_FILE_TOKEN_STORAGE is set`.
- `ANTIGRAVITY_APP_DATA_DIR` and `JETSKI_APP_DATA_DIR` do not relocate state.
- AGY parses Go-style flags: `-model` equals `--model`, `=` and spaced values
  both work, and parse errors exit 2 before starting.

**Also verified on AGY 1.5.23 (macOS arm64).** In the sandbox, AGY used the
alternate app-data directory and read a synthetic Google sign-in token file
from it in forced file mode. The plain control selected the default directory
and tried to load its Google sign-in token from Keychain. The separate plugin
credential-store probe appeared in all runs.

Both switches are undocumented: absent from `agy --help`, the public docs, and
the changelog. If a later build drops the flag, AGY exits 2 before starting. If
it drops the variable, AGY would silently return to the shared keychain sign-in.
So `native_guard` refuses an isolated launch unless the file named first in
`command` resolves to an executable regular file whose SHA-256 is in
`AGY_VERIFIED_BUILDS`. rtr spawns that exact file, so it cannot be swapped
between check and launch. After a sign-in run, a missing token file produces a
warning.

The guard first scanned the executable for marker strings. That was replaced
by an allowlist of digests: a string scan accepts any file containing the
strings, including a script with them in comments, and a future AGY could keep
the strings while changing what the switches do. Approval now rests on the
exact executable whose behaviour was checked in a sandbox. Each new build must
pass `scripts/verify-agy-build.sh` (isolated run, planted credential file, and a
control run without the switches) before its digest is listed.

**Not verified.** A live Google sign-in round trip in file mode (it needs a real
account; the owner's first `rtr add agy <name>` is that test). Background
services such as `agy remote-control` started from a profile. Any build not in
`AGY_VERIFIED_BUILDS`, including other AGY versions and other platforms.

**Limits of the guard.** The digest covers the `agy` executable, not helper
programs AGY places in its app-data directory. rtr hashes and then executes the
same canonical path, so a file replaced in the milliseconds between (for example
by an AGY self-update) would run once; the next launch is refused. Anyone who
can write that file already controls the user's `agy`.

**Still shared across AGY profiles** under the same macOS login:
`~/.gemini/config/` (skills, plugins, MCP servers, rules, projects); plugin and
MCP-server sign-ins (keychain service `antigravity.plugins`, plus
`~/Library/Application Support/antigravity/credential-user-scope`); and an API
key saved through AGY's Gemini-API-key sign-in. rtr passes the environment
through, so `GEMINI_API_KEY` or `AGY_ADC_AUTH` set in the shell applies to every
AGY profile and takes the place of its Google sign-in wherever AGY honours it.
rtr cannot read AGY's usage
limits, so AGY profiles get rotation and weights but no quota routing, and no
conversation catalog.

## State and Concurrency

Config remains hand-editable and is never rewritten during launch. Mutable
round-robin cursors and weighted scores live in `state.toml`; usage events live in `usage.jsonl`.
Both use advisory locks, and state replacement is atomic.

Percentage overrides are fixed shares of automatic selections; unassigned
enabled profiles split the remainder equally. The scheduler uses exact integer
ratios and smooth weighted rotation to avoid random streaks. Its persisted
allocation detects policy changes and discards stale scheduling credit under
the state lock. All-default tools retain the existing equal-rotation cursor.
Explicit launches, resumes, and inspection do not change automatic progress.

The weight command serializes lossless percentage edits under the config lock,
validates the resulting allocation before writing, and prints that transaction's
distribution. Disabled profiles retain settings but receive no automatic share;
zero-share enabled profiles remain available explicitly. Incomplete or excessive
fixed totals are reported instead of silently inflating a low-quota profile's
share. Reset removes all overrides for a tool, including disabled profiles.

Profile-table removal preserves unrelated comments, formatting, and quoted
keys. Equal rotation normalizes stale cursors by modulo; weighted rotation
detects the changed allocation. Profile deletion needs no state rewrite, but
removing the last profile without an override can leave fixed totals incomplete.

Native-home path segments are encoded before joining. Directory creation
rejects symlink components and tightens permissions to `0700`.

## Configuration Philosophy

The schema contains only behavior the launcher uses: commands, skills sources,
profiles, profile enablement, and percentage shares. A `skills_source` on
`[tools.agy]` is rejected because AGY never reads a copied skills tree. Unknown fields fail deserialization so stale
or misspelled settings cannot look active while doing nothing.


## Usage-aware routing

Usage exhaustion is learned from structured newest-turn transcript records,
scoped to the profile that wrote them. Native copied history is preserved for
replay; separate transfer provenance prevents it exhausting the destination.
Automatic launch/fork routing excludes active holds before reserving a rotation
slot, retaining relative configured shares. Explicit profile choices warn and
remain authoritative. Holds expire or clear on success, with a manual clear for
purchased credits and a bounded 15-minute fallback for unknown reset times.

The watchdog surface is `session --json`, `fork --no-picker --dry-run --json`,
and `fork --no-picker --report PATH`; exit 75 means there is no usable profile.
Reports publish prepared identity before child startup. Model and effort follow
the conversation across forks and resumes, below explicit argv and above config
defaults. Quota observations and provenance use separate locked JSON files so
older binaries can continue reading the strict scheduler state schema.
