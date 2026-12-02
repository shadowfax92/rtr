//! Per-tool native contracts: how RTR points a CLI at one profile's isolated
//! home, and how a finished run is resumed. Every tool-agnostic policy
//! (selection, weights, bypass, usage) works from these specs; only
//! [`NativeHome`] knows how a given CLI is told where its state lives.

use std::path::Path;

use anyhow::Result;

/// How the native CLI is pointed at an RTR-owned profile home
/// (`$RTR_STATE_DIR/homes/<tool>/<profile>`).
///
/// This is the seam between tools that read their home from the environment
/// and tools that take it as an argument. The runner turns either variant into
/// child environment and leading arguments; nothing else needs to know which
/// mechanism a tool uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeHome {
    /// The CLI reads its home from environment variables.
    Env {
        home: &'static str,
        secure_storage: Option<&'static str>,
    },
    /// The CLI takes its home as `flag=<path>`, where the path must be relative
    /// to `$HOME/<base>`. `env` are fixed variables that make the CLI keep its
    /// credentials inside that home instead of machine-wide storage, and
    /// `credential_file` is where a completed sign-in then appears.
    ///
    /// `build_markers` are literals the executable must contain before RTR will
    /// launch it isolated. These switches are undocumented, so a build without
    /// them could ignore the variables and silently use the machine-wide
    /// sign-in; see `native_guard`.
    RelativeFlag {
        flag: &'static str,
        base: &'static [&'static str],
        env: &'static [(&'static str, &'static str)],
        credential_file: &'static str,
        build_markers: &'static [&'static str],
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub resume_args: &'static [&'static str],
    pub native_home: NativeHome,
    /// Path under the user's home whose skills are refreshed into each profile.
    /// Empty when the CLI discovers shared skills itself.
    pub default_skills_source: &'static [&'static str],
    pub rebase_external_skill_symlinks: bool,
}

impl ToolSpec {
    /// The variable or flag that names a profile home, for human output and the
    /// `rtr paths` contract.
    pub fn home_selector(&self) -> &'static str {
        match self.native_home {
            NativeHome::Env { home, .. } => home,
            NativeHome::RelativeFlag { flag, .. } => flag,
        }
    }

    /// Every variable RTR sets for an isolated launch. Bypassed launches remove
    /// these so an inherited value cannot redirect or re-isolate the native CLI.
    pub fn native_home_env_keys(&self) -> Vec<&'static str> {
        match self.native_home {
            NativeHome::Env {
                home,
                secure_storage,
            } => std::iter::once(home).chain(secure_storage).collect(),
            NativeHome::RelativeFlag { env, .. } => env.iter().map(|(key, _)| *key).collect(),
        }
    }

    /// Describe where a profile's native state lives for human output.
    pub fn describe_home(&self, home: &Path) -> String {
        match self.native_home {
            NativeHome::Env { home: env, .. } => format!("{env}={}", home.display()),
            NativeHome::RelativeFlag { flag, .. } => {
                format!("{} ({} {flag})", home.display(), self.name)
            }
        }
    }
}

pub const CLAUDE: ToolSpec = ToolSpec {
    name: "claude",
    resume_args: &["--resume"],
    native_home: NativeHome::Env {
        home: "CLAUDE_CONFIG_DIR",
        secure_storage: Some("CLAUDE_SECURESTORAGE_CONFIG_DIR"),
    },
    default_skills_source: &[".claude", "skills"],
    rebase_external_skill_symlinks: true,
};

pub const CODEX: ToolSpec = ToolSpec {
    name: "codex",
    resume_args: &["resume"],
    native_home: NativeHome::Env {
        home: "CODEX_HOME",
        secure_storage: None,
    },
    default_skills_source: &[".codex", "skills"],
    rebase_external_skill_symlinks: true,
};

/// The Antigravity CLI. AGY documents no home variable and by default keeps its
/// Google sign-in in one OS keyring item shared by every launch under the same
/// OS login. Two switches present in AGY 1.5.22, but not in its help or docs,
/// isolate a profile without touching `HOME`:
///
/// - `--app_data_dir=<path relative to ~/.gemini>` relocates its settings,
///   conversations, history, and logs (absolute paths are rejected);
/// - `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true` makes it read, write, and remove
///   the sign-in token only at `<app data dir>/antigravity-oauth-token`.
///
/// `~/.gemini/config` (skills, plugins, MCP servers) stays shared, so there is
/// no skills refresh. `-c` continues the most recent conversation; `-r` needs
/// an ID. If a later AGY drops the flag it exits before starting. If it drops
/// the variable it would silently return to the shared keyring sign-in, so the
/// markers below (the variable, the log line that reports its effect, and the
/// flag's own validation message) must all be present in the executable.
pub const AGY: ToolSpec = ToolSpec {
    name: "agy",
    resume_args: &["-c"],
    native_home: NativeHome::RelativeFlag {
        flag: "--app_data_dir",
        base: &[".gemini"],
        env: &[("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "true")],
        credential_file: "antigravity-oauth-token",
        build_markers: AGY_BUILD_MARKERS,
    },
    default_skills_source: &[],
    rebase_external_skill_symlinks: false,
};

pub const AGY_BUILD_MARKERS: &[&str] = &[
    "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
    "Using file-based token storage because %s is set",
    "invalid --app_data_dir %q",
];

pub const SPECS: &[ToolSpec] = &[CLAUDE, CODEX, AGY];

/// Resolve one of rtr's first-class native-profile tools.
pub fn get(name: &str) -> Result<&'static ToolSpec> {
    SPECS.iter().find(|spec| spec.name == name).ok_or_else(|| {
        anyhow::anyhow!("unsupported subscription tool '{name}' (supported: claude, codex, agy)")
    })
}

pub fn all() -> &'static [ToolSpec] {
    SPECS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_define_tool_runtime_contracts() {
        assert_eq!(get("claude").unwrap().resume_args, &["--resume"]);
        assert_eq!(get("claude").unwrap().home_selector(), "CLAUDE_CONFIG_DIR");
        assert_eq!(
            get("claude").unwrap().native_home_env_keys(),
            vec!["CLAUDE_CONFIG_DIR", "CLAUDE_SECURESTORAGE_CONFIG_DIR"]
        );
        assert_eq!(
            get("claude").unwrap().default_skills_source,
            &[".claude", "skills"]
        );
        assert!(get("claude").unwrap().rebase_external_skill_symlinks);
        assert_eq!(get("codex").unwrap().resume_args, &["resume"]);
        assert_eq!(get("codex").unwrap().home_selector(), "CODEX_HOME");
        assert_eq!(
            get("codex").unwrap().native_home_env_keys(),
            vec!["CODEX_HOME"]
        );
        assert_eq!(
            get("codex").unwrap().default_skills_source,
            &[".codex", "skills"]
        );
        assert!(get("codex").unwrap().rebase_external_skill_symlinks);
        assert_eq!(
            get("codex")
                .unwrap()
                .describe_home(Path::new("/s/homes/codex/p")),
            "CODEX_HOME=/s/homes/codex/p"
        );
        assert!(get("curl").is_err());
    }

    #[test]
    fn agy_selects_its_home_with_a_relative_flag_and_file_credentials() {
        let agy = get("agy").unwrap();
        assert_eq!(agy.resume_args, &["-c"]);
        assert_eq!(agy.home_selector(), "--app_data_dir");
        assert_eq!(
            agy.native_home_env_keys(),
            vec!["AGY_CLI_FORCE_FILE_TOKEN_STORAGE"]
        );
        assert_eq!(
            agy.native_home,
            NativeHome::RelativeFlag {
                flag: "--app_data_dir",
                base: &[".gemini"],
                env: &[("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "true")],
                credential_file: "antigravity-oauth-token",
                build_markers: AGY_BUILD_MARKERS,
            }
        );
        assert_eq!(AGY_BUILD_MARKERS.len(), 3);
        assert!(agy.default_skills_source.is_empty());
        assert_eq!(
            agy.describe_home(Path::new("/s/homes/agy/work")),
            "/s/homes/agy/work (agy --app_data_dir)"
        );
        let error = get("curl").unwrap_err().to_string();
        assert!(error.contains("supported: claude, codex, agy"), "{error}");
    }
}
