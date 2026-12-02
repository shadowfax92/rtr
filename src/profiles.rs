//! Profile inspection commands for the native launcher.

use std::io::{BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::config::{Config, Profile};
use crate::paths::Paths;
use crate::tool_specs;

pub fn render_profile(
    spec: &tool_specs::ToolSpec,
    profile_name: &str,
    profile: &Profile,
    native_home: &Path,
) -> String {
    let tool = spec.name;
    let mut out = format!(
        "{tool}/{profile_name}\n  enabled: {}\n  bypass: {}\n",
        profile.enabled, profile.bypass
    );
    if let Some(percent) = profile.share_percent {
        out.push_str(&format!("  configured share: {percent}%\n"));
    }
    if profile.bypass {
        out.push_str(&format!(
            "  bypass effect: runs use the default {tool} home (no {})\n",
            spec.home_selector()
        ));
    }
    out.push_str(&format!(
        "  native home: {}\n",
        spec.describe_home(native_home)
    ));
    out
}

pub fn run_show_profile(paths: &Paths, tool_name: &str, profile_name: &str) -> Result<()> {
    let spec = tool_specs::get(tool_name)?;
    let cfg = Config::load(&paths.config_file())?;
    let profile = cfg
        .tool(tool_name)?
        .profiles
        .get(profile_name)
        .with_context(|| format!("tool '{tool_name}' has no profile '{profile_name}'"))?;
    print!(
        "{}",
        render_profile(
            spec,
            profile_name,
            profile,
            &paths.profile_home_dir(tool_name, profile_name),
        )
    );
    let allocation = crate::selection::allocation(tool_name, cfg.tool(tool_name)?);
    println!(
        "  automatic share: {}",
        crate::weights::share_label(profile_name, profile, allocation.as_ref().ok())
    );
    if let Err(error) = allocation {
        println!("  automatic selection unavailable: {error}");
    }
    Ok(())
}

#[derive(Debug)]
pub struct ToggleReport {
    pub tool: String,
    pub profile: String,
    pub enabled: bool,
    pub changed: bool,
    pub tool_enabled_remaining: usize,
}

/// Flip one profile's enabled flag under the config lock; idempotent by design.
pub fn set_profile_enabled(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    enabled: bool,
) -> Result<ToggleReport> {
    let spec = tool_specs::get(tool_name)?;
    let config_path = paths.config_file();
    if !config_path.exists() {
        bail!(
            "no config at {} — run `rtr init` first",
            config_path.display()
        );
    }
    crate::file_lock::with_exclusive_lock(&crate::file_lock::lock_path(&config_path), || {
        let mut config = Config::load(&config_path)?;
        let profile = config
            .tool(spec.name)?
            .profiles
            .get(profile_name)
            .with_context(|| format!("tool '{}' has no profile '{profile_name}'", spec.name))?;
        let changed = profile.enabled != enabled;
        if changed {
            if enabled {
                // Re-enabling restores a retained fixed share. Validate before
                // writing so this cannot push the active allocation above 100%.
                config
                    .tool_mut(spec.name)?
                    .profiles
                    .get_mut(profile_name)
                    .unwrap()
                    .enabled = true;
                crate::selection::allocation(spec.name, config.tool(spec.name)?)?;
            }
            crate::config::set_profile_enabled_in_file(
                &config_path,
                &mut config,
                spec.name,
                profile_name,
                enabled,
            )?;
        }
        Ok(ToggleReport {
            tool: spec.name.to_string(),
            profile: profile_name.to_string(),
            enabled,
            changed,
            tool_enabled_remaining: crate::selection::enabled_profiles(config.tool(spec.name)?)
                .len(),
        })
    })
}

/// The command that runs a profile with the native default home, quoted for
/// pasting. Isolation refusals point here as the explicit escape hatch.
pub(crate) fn bypass_command(tool: &str, profile: &str) -> String {
    format!("rtr bypass {tool} {}", management_profile_argument(profile))
}

/// Positionals are shortest unless a leading dash would be parsed as an option.
pub(crate) fn management_profile_argument(profile: &str) -> String {
    let quoted = crate::runner::shell_quote(profile);
    if profile.starts_with('-') {
        format!("-p={quoted}")
    } else {
        quoted
    }
}

pub fn render_toggle_report(report: &ToggleReport) -> String {
    let target = format!("{}/{}", report.tool, report.profile);
    let profile_argument = management_profile_argument(&report.profile);
    let state = if report.enabled {
        "enabled"
    } else {
        "disabled"
    };
    let mut out = match (report.changed, report.enabled) {
        (false, _) => format!("{target} is already {state}\n"),
        (true, true) => format!("Enabled {target}\n"),
        (true, false) => format!(
            "Disabled {target} (re-enable with: rtr enable {} {profile_argument})\n",
            report.tool
        ),
    };
    if !report.enabled && report.tool_enabled_remaining == 0 {
        out.push_str(&format!(
            "note: tool '{}' has no enabled profiles\n",
            report.tool
        ));
    }
    out
}

pub fn run_set_profile_enabled(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    enabled: bool,
) -> Result<()> {
    let report = set_profile_enabled(paths, tool_name, profile_name, enabled)?;
    print!("{}", render_toggle_report(&report));
    Ok(())
}

#[derive(Debug)]
pub struct BypassReport {
    pub tool: String,
    pub profile: String,
    pub bypass: bool,
    pub changed: bool,
    pub enabled: bool,
}

/// Flip one profile's bypass flag under the config lock; idempotent by design.
pub fn set_profile_bypass(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    bypass: bool,
) -> Result<BypassReport> {
    let spec = tool_specs::get(tool_name)?;
    let config_path = paths.config_file();
    if !config_path.exists() {
        bail!(
            "no config at {} — run `rtr init` first",
            config_path.display()
        );
    }
    crate::file_lock::with_exclusive_lock(&crate::file_lock::lock_path(&config_path), || {
        let mut config = Config::load(&config_path)?;
        let profile = config
            .tool(spec.name)?
            .profiles
            .get(profile_name)
            .with_context(|| format!("tool '{}' has no profile '{profile_name}'", spec.name))?;
        let changed = profile.bypass != bypass;
        let enabled = profile.enabled;
        if changed {
            crate::config::set_profile_bypass_in_file(
                &config_path,
                &mut config,
                spec.name,
                profile_name,
                bypass,
            )?;
        }
        Ok(BypassReport {
            tool: spec.name.to_string(),
            profile: profile_name.to_string(),
            bypass,
            changed,
            enabled,
        })
    })
}

pub fn render_bypass_report(report: &BypassReport) -> String {
    let target = format!("{}/{}", report.tool, report.profile);
    let mut out = match (report.changed, report.bypass) {
        (false, true) => format!("{target} is already bypassed\n"),
        (false, false) => format!("{target} is already unbypassed\n"),
        (true, true) => format!(
            "Bypassed {target} — runs use the default {} home (undo with: rtr unbypass {} {})\n",
            report.tool,
            report.tool,
            management_profile_argument(&report.profile)
        ),
        (true, false) => {
            format!("Unbypassed {target} — runs use its isolated native home again\n")
        }
    };
    if report.bypass && !report.enabled {
        out.push_str(&format!(
            "note: {target} is disabled; bypass takes effect once enabled\n"
        ));
    }
    out
}

pub fn run_set_profile_bypass(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    bypass: bool,
) -> Result<()> {
    let report = set_profile_bypass(paths, tool_name, profile_name, bypass)?;
    print!("{}", render_bypass_report(&report));
    Ok(())
}

pub fn run_remove_profile(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    assume_yes: bool,
) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    remove_profile_with_io(
        paths,
        tool_name,
        profile_name,
        assume_yes,
        &mut stdin.lock(),
        &mut stdout.lock(),
    )?;
    Ok(())
}

fn remove_profile_with_io<R: BufRead, W: Write>(
    paths: &Paths,
    tool_name: &str,
    profile_name: &str,
    assume_yes: bool,
    input: &mut R,
    output: &mut W,
) -> Result<bool> {
    let spec = tool_specs::get(tool_name)?;
    let config_path = paths.config_file();
    if !config_path.exists() {
        bail!(
            "no config at {} — run `rtr init` first",
            config_path.display()
        );
    }
    let config = Config::load(&config_path)?;
    let tool = config.tool(spec.name)?;
    if !tool.profiles.contains_key(profile_name) {
        bail!("tool '{}' has no profile '{profile_name}'", spec.name);
    }

    let profile_home = paths.profile_home_dir(spec.name, profile_name);
    output.write_all(b"Profile home to delete: ")?;
    output.write_all(profile_home.as_os_str().as_bytes())?;
    output.write_all(b"\n")?;
    if !assume_yes {
        write!(
            output,
            "Permanently delete {}/{} and its auth and sessions? [y/N] ",
            spec.name, profile_name
        )?;
        output.flush()?;
        let mut answer = String::new();
        input.read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            writeln!(output, "Cancelled.")?;
            return Ok(false);
        }
    }

    crate::file_lock::with_exclusive_lock(&crate::file_lock::lock_path(&config_path), || {
        let mut config = Config::load(&config_path)?;
        let tool = config.tool(spec.name)?;
        if !tool.profiles.contains_key(profile_name) {
            bail!("tool '{}' has no profile '{profile_name}'", spec.name);
        }
        if !crate::config::remove_profile_entry_in_file(
            &config_path,
            &mut config,
            spec.name,
            profile_name,
        )? {
            bail!("tool '{}' has no profile '{profile_name}'", spec.name);
        }
        Ok(())
    })?;

    paths.remove_profile_home_dir(spec.name, profile_name)?;
    writeln!(output, "Removed profile: {}/{}", spec.name, profile_name)?;
    Ok(true)
}

pub fn render_status(paths: &Paths, cfg: &Config, tool_filter: Option<&str>) -> Result<String> {
    use std::fmt::Write as _;

    if let Some(name) = tool_filter {
        if !cfg.tools.contains_key(name) {
            bail!("no tool named '{name}' in config.toml");
        }
    }

    let mut out = String::from("rtr status\n\ntools:\n");
    for (name, tool) in &cfg.tools {
        if tool_filter.is_some_and(|filter| filter != name) {
            continue;
        }
        let _ = writeln!(out, "  {name}");
        let _ = writeln!(out, "    command:  {}", tool.command.join(" "));
        if !tool.args.is_empty() {
            let _ = writeln!(out, "    args:     {}", tool.args.join(" "));
        }
        if tool.profiles.is_empty() {
            let _ = writeln!(out, "    profiles: (none)");
            continue;
        }
        let _ = writeln!(out, "    profiles:");
        for (profile_name, profile) in &tool.profiles {
            let annotation = match (profile.enabled, profile.bypass) {
                (true, false) => "",
                (true, true) => " [bypassed]",
                (false, false) => " [disabled]",
                (false, true) => " [disabled, bypassed]",
            };
            let resolved_home = paths.profile_home_dir(name, profile_name);
            let home = resolved_home.to_str().with_context(|| {
                format!("resolved home for {name}/{profile_name} is not valid UTF-8")
            })?;
            let _ = writeln!(out, "      {profile_name}{annotation}: {home}");
        }
    }
    Ok(out)
}

pub fn print_status(paths: &Paths, tool_filter: Option<&str>) -> Result<()> {
    let cfg = Config::load(&paths.config_file())?;
    print!("{}", render_status(paths, &cfg, tool_filter)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;

    fn test_paths(root: &Path) -> Paths {
        Paths {
            config_dir: root.join("config"),
            state_dir: root.join("state"),
        }
    }

    fn write_config(paths: &Paths, text: &str) -> PathBuf {
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        let path = paths.config_file();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn toggle_changes_state_once_and_is_idempotent_without_rewriting() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let path = write_config(
            &paths,
            "# mine\n[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\n[tools.codex.profiles.b]\n",
        );

        let disabled = set_profile_enabled(&paths, "codex", "a", false).unwrap();
        assert!(disabled.changed);
        assert_eq!(disabled.tool_enabled_remaining, 1);
        let after_change = std::fs::read_to_string(&path).unwrap();
        assert!(after_change.contains("# mine"), "{after_change}");

        let changed_meta = std::fs::metadata(&path).unwrap();
        let repeat = set_profile_enabled(&paths, "codex", "a", false).unwrap();
        assert!(!repeat.changed);
        assert_eq!(repeat.tool_enabled_remaining, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after_change);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            changed_meta.modified().unwrap()
        );

        let enabled = set_profile_enabled(&paths, "codex", "a", true).unwrap();
        assert!(enabled.changed);
        assert_eq!(enabled.tool_enabled_remaining, 2);
    }

    #[test]
    fn toggle_rejects_unknown_tool_or_profile_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let original = "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\n";
        let path = write_config(&paths, original);

        for (tool, profile, expected) in [
            ("curl", "a", "unsupported subscription tool 'curl'"),
            ("codex", "ghost", "tool 'codex' has no profile 'ghost'"),
        ] {
            let err = set_profile_enabled(&paths, tool, profile, false)
                .unwrap_err()
                .to_string();
            assert!(err.contains(expected), "{tool}/{profile}: {err}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn toggle_without_config_points_to_init_and_creates_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());

        let err = set_profile_enabled(&paths, "codex", "a", false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("rtr init"), "{err}");
        assert!(!paths.config_dir.exists());
    }

    #[test]
    fn concurrent_toggles_on_different_profiles_both_persist() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        write_config(
            &paths,
            "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\n[tools.codex.profiles.b]\n",
        );

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = [("codex", "a"), ("codex", "b")]
            .into_iter()
            .map(|(tool, profile)| {
                let barrier = std::sync::Arc::clone(&barrier);
                let paths = paths.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    set_profile_enabled(&paths, tool, profile, false)
                })
            })
            .collect();
        for handle in handles {
            assert!(handle.join().unwrap().unwrap().changed);
        }

        let config = Config::load(&paths.config_file()).unwrap();
        assert!(!config.tool("codex").unwrap().profiles["a"].enabled);
        assert!(!config.tool("codex").unwrap().profiles["b"].enabled);
    }

    #[test]
    fn bypass_toggle_is_idempotent_and_preserves_disabled_state() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let path = write_config(
            &paths,
            "# mine\n[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\nenabled = false\n",
        );

        let bypassed = set_profile_bypass(&paths, "codex", "a", true).unwrap();
        assert!(bypassed.changed);
        assert!(bypassed.bypass);
        assert!(!bypassed.enabled);
        let after_change = std::fs::read_to_string(&path).unwrap();
        assert!(after_change.contains("# mine"), "{after_change}");

        let changed_meta = std::fs::metadata(&path).unwrap();
        let repeat = set_profile_bypass(&paths, "codex", "a", true).unwrap();
        assert!(!repeat.changed);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after_change);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            changed_meta.modified().unwrap()
        );

        let restored = set_profile_bypass(&paths, "codex", "a", false).unwrap();
        assert!(restored.changed);
        assert!(!restored.bypass);
        assert!(!restored.enabled);
    }

    #[test]
    fn bypass_toggle_rejects_unknown_targets_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let original = "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\n";
        let path = write_config(&paths, original);

        for (tool, profile, expected) in [
            ("curl", "a", "unsupported subscription tool 'curl'"),
            ("codex", "ghost", "tool 'codex' has no profile 'ghost'"),
        ] {
            let err = set_profile_bypass(&paths, tool, profile, true)
                .unwrap_err()
                .to_string();
            assert!(err.contains(expected), "profile {tool}/{profile}: {err}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn concurrent_bypass_toggles_on_different_profiles_both_persist() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        write_config(
            &paths,
            "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.a]\n[tools.codex.profiles.b]\n",
        );

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|target| {
                let barrier = std::sync::Arc::clone(&barrier);
                let paths = paths.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    set_profile_bypass(&paths, "codex", target, true)
                })
            })
            .collect();
        for handle in handles {
            assert!(handle.join().unwrap().unwrap().changed);
        }

        let config = Config::load(&paths.config_file()).unwrap();
        assert!(config.tool("codex").unwrap().profiles["a"].bypass);
        assert!(config.tool("codex").unwrap().profiles["b"].bypass);
    }

    #[test]
    fn bypass_toggle_messages_explain_effect_and_undo() {
        let report = |bypass, changed, enabled| BypassReport {
            tool: "codex".to_string(),
            profile: "personal".to_string(),
            bypass,
            changed,
            enabled,
        };
        assert_eq!(
            render_bypass_report(&report(true, true, true)),
            "Bypassed codex/personal — runs use the default codex home (undo with: rtr unbypass codex personal)\n"
        );
        assert_eq!(
            render_bypass_report(&report(false, true, true)),
            "Unbypassed codex/personal — runs use its isolated native home again\n"
        );
        assert_eq!(
            render_bypass_report(&report(true, false, false)),
            "codex/personal is already bypassed\nnote: codex/personal is disabled; bypass takes effect once enabled\n"
        );
        assert_eq!(
            render_bypass_report(&report(false, false, false)),
            "codex/personal is already unbypassed\n"
        );

        let quoted = render_bypass_report(&BypassReport {
            tool: "codex".to_string(),
            profile: "work team".to_string(),
            bypass: true,
            changed: true,
            enabled: true,
        });
        assert_eq!(
            quoted,
            "Bypassed codex/work team — runs use the default codex home (undo with: rtr unbypass codex 'work team')\n"
        );
    }

    #[test]
    fn toggle_messages_tell_one_consistent_story() {
        let report = |enabled, changed, remaining| ToggleReport {
            tool: "codex".to_string(),
            profile: "personal".to_string(),
            enabled,
            changed,
            tool_enabled_remaining: remaining,
        };
        assert_eq!(
            render_toggle_report(&report(false, true, 1)),
            "Disabled codex/personal (re-enable with: rtr enable codex personal)\n"
        );
        assert_eq!(
            render_toggle_report(&report(false, true, 0)),
            "Disabled codex/personal (re-enable with: rtr enable codex personal)\nnote: tool 'codex' has no enabled profiles\n"
        );
        assert_eq!(
            render_toggle_report(&report(true, true, 2)),
            "Enabled codex/personal\n"
        );
        assert_eq!(
            render_toggle_report(&report(false, false, 0)),
            "codex/personal is already disabled\nnote: tool 'codex' has no enabled profiles\n"
        );
        assert_eq!(
            render_toggle_report(&report(true, false, 1)),
            "codex/personal is already enabled\n"
        );

        let quoted = render_toggle_report(&ToggleReport {
            tool: "codex".to_string(),
            profile: "work team".to_string(),
            enabled: false,
            changed: true,
            tool_enabled_remaining: 1,
        });
        assert_eq!(
            quoted,
            "Disabled codex/work team (re-enable with: rtr enable codex 'work team')\n"
        );

        let leading_hyphen = render_toggle_report(&ToggleReport {
            tool: "codex".to_string(),
            profile: "-work".to_string(),
            enabled: false,
            changed: true,
            tool_enabled_remaining: 1,
        });
        assert_eq!(
            leading_hyphen,
            "Disabled codex/-work (re-enable with: rtr enable codex -p=-work)\n"
        );
    }

    fn write_removal_fixture(paths: &Paths) {
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(
            paths.config_file(),
            "# keep\n[tools.codex]\ncommand = [\"codex\"]\n\n[tools.codex.profiles.personal]\n\n[tools.codex.profiles.work]\n",
        )
        .unwrap();
        for profile in ["personal", "work"] {
            let home = paths.ensure_profile_home_dir("codex", profile).unwrap();
            std::fs::write(home.join("auth.json"), profile).unwrap();
        }
    }

    #[test]
    fn profile_views_contain_only_native_launcher_state() {
        let cfg =
            Config::parse("[tools.codex]\ncommand=[\"codex\"]\n[tools.codex.profiles.personal]\n")
                .unwrap();
        let list = crate::profile_overview::render(
            &cfg,
            Some(&crate::usage::Stats::new()),
            "all time",
            crate::output::Style::default(),
        );
        assert!(
            list.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("personal enabled isolated 100% 0 0"),
            "{list}"
        );

        let profile = cfg.tool("codex").unwrap().profiles.get("personal").unwrap();
        let shown = render_profile(
            &tool_specs::CODEX,
            "personal",
            profile,
            Path::new("/state/homes/codex/personal"),
        );
        assert!(shown.contains("CODEX_HOME=/state/homes/codex/personal"));

        let paths = Paths {
            config_dir: PathBuf::from("/config"),
            state_dir: PathBuf::from("/state"),
        };
        let status = render_status(&paths, &cfg, None).unwrap();
        assert!(status.contains("  codex\n"), "{status}");
        for removed in ["proxy", "host", "CA", "trust", "rewrite", "capture"] {
            assert!(!list.contains(removed), "{list}");
            assert!(!shown.contains(removed), "{shown}");
            assert!(!status.contains(removed), "{status}");
        }
    }

    #[test]
    fn profile_views_mark_bypassed_enabled_and_disabled_profiles() {
        let cfg = Config::parse(
            "[tools.codex]\ncommand=[\"codex\"]\n[tools.codex.profiles.personal]\nbypass = true\n[tools.codex.profiles.work]\nenabled = false\nbypass = true\n",
        )
        .unwrap();
        let list = crate::profile_overview::render(
            &cfg,
            Some(&crate::usage::Stats::new()),
            "all time",
            crate::output::Style::default(),
        );
        assert!(
            list.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("personal enabled bypassed 100% 0 0"),
            "{list}"
        );
        assert!(
            list.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("work disabled bypassed 0% 0 0"),
            "{list}"
        );

        let shown = render_profile(
            &tool_specs::CODEX,
            "personal",
            &cfg.tool("codex").unwrap().profiles["personal"],
            Path::new("/state/homes/codex/personal"),
        );
        assert!(shown.contains("  bypass: true\n"), "{shown}");
        assert!(
            shown.contains("runs use the default codex home (no CODEX_HOME)"),
            "{shown}"
        );

        let paths = Paths {
            config_dir: PathBuf::from("/config"),
            state_dir: PathBuf::from("/state"),
        };
        let status = render_status(&paths, &cfg, None).unwrap();
        assert!(
            status.contains("personal [bypassed]: /state/homes/codex/personal"),
            "{status}"
        );
        assert!(
            status.contains("work [disabled, bypassed]: /state/homes/codex/work"),
            "{status}"
        );
    }

    #[test]
    fn agy_profile_views_name_the_home_flag_instead_of_a_variable() {
        let cfg = Config::parse(
            "[tools.agy]\ncommand=[\"agy\"]\n[tools.agy.profiles.work]\n[tools.agy.profiles.home]\nbypass = true\n",
        )
        .unwrap();
        let profiles = &cfg.tool("agy").unwrap().profiles;

        let shown = render_profile(
            &tool_specs::AGY,
            "work",
            &profiles["work"],
            Path::new("/state/homes/agy/work"),
        );
        assert!(
            shown.contains("  native home: /state/homes/agy/work (agy --app_data_dir)\n"),
            "{shown}"
        );
        assert!(!shown.contains("bypass effect"), "{shown}");

        let bypassed = render_profile(
            &tool_specs::AGY,
            "home",
            &profiles["home"],
            Path::new("/state/homes/agy/home"),
        );
        assert!(
            bypassed.contains("runs use the default agy home (no --app_data_dir)"),
            "{bypassed}"
        );

        // rtr reads no AGY usage state, so both rows show an unknown balance.
        let list = crate::profile_overview::render(
            &cfg,
            Some(&crate::usage::Stats::new()),
            "all time",
            crate::output::Style::default(),
        )
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
        assert!(list.contains("work enabled isolated 50% 0 0 -"), "{list}");
        assert!(list.contains("home enabled bypassed 50% 0 0 -"), "{list}");
    }

    #[test]
    fn status_lists_exact_resolved_homes_and_filters_without_creating_them() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let cfg = Config::parse(
            "[tools.claude]\ncommand=[\"claude\"]\n[tools.claude.profiles.work]\n[tools.codex]\ncommand=[\"codex\", \"--full-auto\"]\n[tools.codex.profiles.\"Work Team\"]\nenabled=false\n[tools.codex.profiles.personal]\nbypass=true\n",
        )
        .unwrap();
        assert!(!paths.state_dir.exists());

        let all = render_status(&paths, &cfg, None).unwrap();
        assert_eq!(
            all,
            format!(
                "rtr status\n\ntools:\n  claude\n    command:  claude\n    profiles:\n      work: {}\n  codex\n    command:  codex --full-auto\n    profiles:\n      Work Team [disabled]: {}\n      personal [bypassed]: {}\n",
                paths.state_dir.join("homes/claude/work").display(),
                paths
                    .state_dir
                    .join("homes/codex/%57ork%20%54eam")
                    .display(),
                paths.state_dir.join("homes/codex/personal").display(),
            )
        );

        let codex = render_status(&paths, &cfg, Some("codex")).unwrap();
        assert_eq!(
            codex,
            format!(
                "rtr status\n\ntools:\n  codex\n    command:  codex --full-auto\n    profiles:\n      Work Team [disabled]: {}\n      personal [bypassed]: {}\n",
                paths
                    .state_dir
                    .join("homes/codex/%57ork%20%54eam")
                    .display(),
                paths.state_dir.join("homes/codex/personal").display(),
            )
        );
        assert!(!paths.state_dir.exists());
    }

    #[test]
    fn profile_removal_can_be_cancelled_without_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_removal_fixture(&paths);
        let before = std::fs::read_to_string(paths.config_file()).unwrap();
        let mut input = std::io::Cursor::new(b"n\n");
        let mut output = Vec::new();

        assert!(!remove_profile_with_io(
            &paths,
            "codex",
            "personal",
            false,
            &mut input,
            &mut output,
        )
        .unwrap());

        assert_eq!(
            std::fs::read_to_string(paths.config_file()).unwrap(),
            before
        );
        assert!(paths
            .profile_home_dir("codex", "personal")
            .join("auth.json")
            .is_file());
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("Profile home to delete:"), "{output}");
        assert!(output.contains("Cancelled"), "{output}");
    }

    #[test]
    fn profile_removal_prints_exact_non_utf8_home_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = test_paths(dir.path());
        paths.state_dir = dir
            .path()
            .join(std::ffi::OsString::from_vec(b"state-\xff".to_vec()));
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(
            paths.config_file(),
            "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.personal]\n",
        )
        .unwrap();
        let mut input = std::io::Cursor::new(b"n\n");
        let mut output = Vec::new();

        remove_profile_with_io(&paths, "codex", "personal", false, &mut input, &mut output)
            .unwrap();

        let expected_path = paths.profile_home_dir("codex", "personal");
        let expected = expected_path.as_os_str().as_bytes();
        assert!(
            output
                .windows(expected.len())
                .any(|window| window == expected),
            "output did not contain exact path bytes: {output:?}"
        );
    }

    #[test]
    fn confirmed_profile_removal_deletes_only_the_selected_profile() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_removal_fixture(&paths);
        let mut input = std::io::empty();
        let mut output = Vec::new();

        assert!(
            remove_profile_with_io(&paths, "codex", "personal", true, &mut input, &mut output,)
                .unwrap()
        );

        let config = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(config.contains("# keep"), "{config}");
        assert!(!config.contains("profiles.personal"), "{config}");
        assert!(config.contains("profiles.work"), "{config}");
        assert!(!paths.profile_home_dir("codex", "personal").exists());
        assert!(paths
            .profile_home_dir("codex", "work")
            .join("auth.json")
            .is_file());
    }

    #[test]
    fn unknown_profile_is_rejected_before_home_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_removal_fixture(&paths);
        let mut input = std::io::empty();
        let mut output = Vec::new();

        let error =
            remove_profile_with_io(&paths, "codex", "missing", true, &mut input, &mut output)
                .unwrap_err()
                .to_string();

        assert!(error.contains("no profile 'missing'"), "{error}");
        assert!(paths
            .profile_home_dir("codex", "personal")
            .join("auth.json")
            .is_file());
    }
}
