use std::path::{Path, PathBuf};

use rtr::paths::Paths;
use rtr::runner;
use rtr::state::State;
use rtr::usage;
mod support;
use support::drive_picker;

fn toml_path(path: &Path) -> String {
    toml::Value::String(path.display().to_string()).to_string()
}

fn test_paths(root: &Path) -> Paths {
    Paths {
        config_dir: root.join("config"),
        state_dir: root.join("state"),
    }
}

fn empty_skills_source(root: &Path) -> PathBuf {
    let source = root.join("skills");
    std::fs::create_dir_all(&source).unwrap();
    source
}

fn write_config(paths: &Paths, text: &str) {
    std::fs::create_dir_all(&paths.config_dir).unwrap();
    std::fs::write(paths.config_file(), text).unwrap();
}

#[test]
fn sessions_lists_only_native_sessions_for_the_process_current_directory() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let project = temp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    write_config(
        &paths,
        r#"
[tools.codex]
command = ["codex"]
[tools.codex.profiles.personal]
"#,
    );
    let sessions = paths
        .profile_home_dir("codex", "personal")
        .join("sessions/2026/07/31");
    std::fs::create_dir_all(&sessions).unwrap();
    for (id, cwd) in [
        ("here-session", project.as_path()),
        ("other-session", temp.path()),
    ] {
        std::fs::write(
            sessions.join(format!("rollout-{id}.jsonl")),
            format!(
                "{}\n",
                serde_json::json!({
                    "timestamp": "2026-07-31T12:00:00Z",
                    "type": "session_meta",
                    "payload": {
                        "id": id,
                        "cwd": cwd,
                        "timestamp": "2026-07-31T12:00:00Z"
                    }
                })
            ),
        )
        .unwrap();
    }

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["sessions", "--here", "--list"])
        .current_dir(&project)
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("codex"), "{stdout}");
    assert!(stdout.contains("personal"), "{stdout}");
    assert!(stdout.contains("here-session"), "{stdout}");
    assert!(!stdout.contains("other-session"), "{stdout}");
}

#[test]
fn bypassed_run_removes_inherited_home_without_touching_profile_or_default_home() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let marker = temp.path().join("child-home.txt");
    let user_home = temp.path().join("user-home");
    std::fs::create_dir(&user_home).unwrap();
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf '%s' \"${{CODEX_HOME-unset}}\" > \"$1\"", "runner", {}]
copy = [{{ source = {}, destination = "skills" }}]

[tools.codex.profiles.personal]
bypass = true
"#,
            toml_path(&marker),
            toml_path(&temp.path().join("must-not-be-read"))
        ),
    );

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["codex", "--profile", "personal"])
        .env("HOME", &user_home)
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .env("CODEX_HOME", "/inherited/bad-profile")
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        concat!(
            "rtr: bypass codex/personal — launching codex with its default home (no CODEX_HOME; undo: rtr unbypass codex personal)\n",
            "rtr: starting codex in profile 'personal' · model native default\n",
            "rtr: codex ran in profile 'personal' — resume: rtr codex -p personal resume\n"
        )
    );
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "unset");
    assert!(!paths.profile_home_dir("codex", "personal").exists());
    assert!(!user_home.join(".codex").exists());
    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert!(events[0].bypass);
}

#[tokio::test]
async fn direct_run_forwards_native_home_arguments_exit_and_usage_without_artifacts() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let marker = temp.path().join("child.txt");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf 'home=%s\n' \"$CODEX_HOME\" > {}; printf '%s\n' \"$@\" >> {}; exit 6", "runner", "base"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            marker.display(),
            marker.display(),
            toml_path(&skills)
        ),
    );

    let code = runner::run_subscription_tool(
        &paths,
        "codex",
        Some("personal"),
        &["--model".into(), "gpt-5.5".into()],
    )
    .await
    .unwrap();
    assert_eq!(code, 6);
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!(
            "home={}\nbase\n--model\ngpt-5.5\n",
            paths.profile_home_dir("codex", "personal").display()
        )
    );

    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tool, "codex");
    assert_eq!(events[0].profile, "personal");
    assert_eq!(events[0].exit_code, Some(6));
    assert!(!paths.state_dir.join("runs").exists());
}

#[tokio::test]
async fn runtime_arguments_override_tool_defaults_without_native_flag_duplicates() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let marker = temp.path().join("merged-args.txt");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf '%s\n' \"$@\" > {}", "runner"]
args = [
  "--dangerously-bypass-approvals-and-sandbox",
  "-m", "gpt-default",
  "-c", "model_reasoning_effort=max",
  "-c", "web_search=true",
]

[tools.codex.profiles.personal]
"#,
            marker.display()
        ),
    );

    let code = runner::run_subscription_tool(
        &paths,
        "codex",
        Some("personal"),
        &[
            "--dangerously-bypass-approvals-and-sandbox".into(),
            "-m".into(),
            "gpt-override".into(),
            "-c".into(),
            "model_reasoning_effort=high".into(),
        ],
    )
    .await
    .unwrap();

    assert_eq!(code, 0);
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        "-c\nweb_search=true\n--dangerously-bypass-approvals-and-sandbox\n-m\ngpt-override\n-c\nmodel_reasoning_effort=high\n"
    );
}

#[test]
fn alias_arguments_allow_an_appended_profile_and_native_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let marker = temp.path().join("alias-args.txt");
    let child_script = toml::Value::String(
        "marker=$1; shift; printf 'home=%s\\n' \"$CLAUDE_CONFIG_DIR\" > \"$marker\"; printf '%s\\n' \"$@\" >> \"$marker\""
            .into(),
    );
    write_config(
        &paths,
        &format!(
            r#"
[tools.claude]
command = ["sh", "-c", {}, "runner", {}]
copy = []

[tools.claude.profiles.aaa]

[tools.claude.profiles.eng]
"#,
            child_script,
            toml_path(&marker),
        ),
    );

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args([
            "claude",
            "--effort",
            "max",
            "--model",
            "claude-opus-5",
            "--dangerously-skip-permissions",
            "-p",
            "eng",
            "--effort=xhigh",
            "--model=claude-fable-5",
            "--dangerously-skip-permissions",
        ])
        .env("HOME", temp.path().join("home"))
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        format!(
            "home={}\n--effort=xhigh\n--model=claude-fable-5\n--dangerously-skip-permissions\n",
            paths.profile_home_dir("claude", "eng").display()
        )
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with(
            "rtr: starting claude in profile 'eng' · model claude-fable-5 · effort xhigh\n"
        ),
        "{output:?}"
    );
    assert!(stderr.contains("claude ran in profile 'eng'"), "{output:?}");
}

#[test]
fn startup_summary_precedes_child_output_and_reports_merged_codex_settings() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let child = toml::Value::String(
        "printf '{\"ok\":true}\\n'; printf 'native child started\\n' >&2; exit 6".into(),
    );
    let cases = [
        (
            "['-m', 'gpt-configured', '-c', 'model_reasoning_effort=max']",
            vec![
                "--model=gpt-override",
                "-c",
                "model_reasoning_effort=\"xhigh\"",
            ],
            "model gpt-override · effort xhigh",
        ),
        (
            "['--config=model=\"gpt-from-config\"', '-c', 'model_reasoning_effort=\"high\"']",
            vec![],
            "model gpt-from-config · effort high",
        ),
        ("[]", vec![], "model native default"),
    ];
    for (defaults, runtime, expected) in cases {
        write_config(
            &paths,
            &format!(
                "[tools.codex]\ncommand = ['sh', '-c', {child}, 'runner']\nargs = {defaults}\ncopy = []\n[tools.codex.profiles.personal]\n"
            ),
        );
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .arg("codex")
            .args(runtime)
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(6), "{output:?}");
        assert_eq!(output.stdout, b"{\"ok\":true}\n");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.starts_with(&format!(
                "rtr: starting codex in profile 'personal' · {expected}\nnative child started\n"
            )),
            "{stderr}"
        );
        assert!(!stderr.contains('\x1b'), "{stderr:?}");
        assert!(stderr.ends_with(" (exit 6)\n"), "{stderr}");
    }
}

#[test]
fn startup_summary_colors_terminal_output_and_respects_no_color() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        "[tools.claude]\ncommand = ['true']\nargs = ['--model', 'claude-opus-5-5', '--effort', 'xhigh']\ncopy = []\n[tools.claude.profiles.eng]\n",
    );
    let colored = support::drive_terminal(&paths, temp.path(), &["claude"], &[], &[]);
    assert!(
        colored.starts_with("\x1b[2mrtr:\x1b[0m starting claude in profile '\x1b[1;36meng\x1b[0m' · model \x1b[32mclaude-opus-5-5\x1b[0m · effort xhigh\r\n"),
        "{colored:?}"
    );
    let plain =
        support::drive_terminal(&paths, temp.path(), &["claude"], &[], &[("NO_COLOR", "1")]);
    assert!(
        plain.starts_with(
            "rtr: starting claude in profile 'eng' · model claude-opus-5-5 · effort xhigh\r\n"
        ),
        "{plain:?}"
    );
    assert!(!plain.contains('\x1b'), "{plain:?}");
}

#[test]
fn startup_summary_preserves_settings_after_claude_continue_flag() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        "[tools.claude]\ncommand = ['true']\ncopy = []\n[tools.claude.profiles.work]\n",
    );
    for args in [
        vec!["-c", "--model", "opus", "--effort", "high"],
        vec!["-c", "--effort", "high", "--model", "opus"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .arg("claude")
            .args(args)
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .env("COLUMNS", "160")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .starts_with("rtr: starting claude in profile 'work' · model opus · effort high\n"),
            "{output:?}"
        );
    }
}

#[test]
fn startup_summary_write_failure_still_launches_the_child() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        "[tools.claude]\ncommand = ['sh', '-c', 'printf child-started; exit 6']\ncopy = []\n[tools.claude.profiles.work]\n",
    );
    // A closed socket peer makes stderr writes fail with EPIPE without relying
    // on platform-specific devices. The child only needs stdout to do its work.
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .arg("claude")
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .stderr(std::os::fd::OwnedFd::from(writer))
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"child-started", "{output:?}");
    assert_eq!(output.status.code(), Some(6), "{output:?}");
}

#[tokio::test]
async fn exact_conversation_launch_uses_its_isolated_profile_even_when_disabled_and_bypassed() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let marker = temp.path().join("exact-launch.txt");
    let project = temp.path().join("recorded-project");
    std::fs::create_dir(&project).unwrap();
    write_config(
        &paths,
        &format!(
            r#"
[tools.claude]
command = ["sh", "-c", {}, "runner", {}, "base"]

[tools.claude.profiles.archived]
enabled = false
bypass = true
"#,
            toml::Value::String(
                "exact_marker=$1; shift; printf 'config=%s\\nsecure=%s\\ncwd=%s\\n' \"$CLAUDE_CONFIG_DIR\" \"$CLAUDE_SECURESTORAGE_CONFIG_DIR\" \"$PWD\" > \"$exact_marker\"; printf '%s\\n' \"$@\" >> \"$exact_marker\"".into()
            ),
            toml_path(&marker)
        ),
    );

    let code = runner::run_isolated_profile_tool(
        &paths,
        "claude",
        "archived",
        &[
            "--resume".into(),
            "session-id".into(),
            "--fork-session".into(),
        ],
        Some(&project),
    )
    .await
    .unwrap();

    assert_eq!(code, 0);
    let home = paths.profile_home_dir("claude", "archived");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!(
            "config={}\nsecure={}\ncwd={}\nbase\n--resume\nsession-id\n--fork-session\n",
            home.display(),
            home.display(),
            project.canonicalize().unwrap().display()
        )
    );
    assert!(!paths.state_file().exists());
    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert!(!events[0].bypass);
}

#[test]
fn sessions_json_exposes_versioned_cross_profile_identity_and_native_title() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let project = temp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    write_config(
        &paths,
        r#"
[tools.codex]
command = ["codex"]
[tools.codex.profiles.eng]
"#,
    );
    let id = "json-session-id";
    let home = paths.profile_home_dir("codex", "eng");
    let transcript = home.join("sessions/2026/08/20/rollout-json-session-id.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(
        transcript,
        format!(
            "{}\n",
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": project, "timestamp": "2026-08-20T18:00:00Z"}
            })
        ),
    )
    .unwrap();
    std::fs::write(
        home.join("session_index.jsonl"),
        format!(
            "{}\n",
            serde_json::json!({"id": id, "thread_name": "release work"})
        ),
    )
    .unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["sessions", "--json"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["conversations"][0]["tool"], "codex");
    assert_eq!(json["conversations"][0]["profile"], "eng");
    assert_eq!(json["conversations"][0]["id"], id);
    assert_eq!(json["conversations"][0]["native_name"], "release work");
    assert_eq!(json["conversations"][0]["title"], "release work");
    assert!(json["conversations"][0]["key"]
        .as_str()
        .unwrap()
        .starts_with("v1:codex:"));
    assert!(json["conversations"][0].get("transcript_path").is_none());
}

#[test]
fn terminal_picker_filters_and_matches_work_without_alt() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        r#"
[tools.codex]
command = ["codex"]
[tools.codex.profiles.eng]
"#,
    );
    let transcript = paths
        .profile_home_dir("codex", "eng")
        .join("sessions/2026/08/20/rollout-shortcuts.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    let records = [
        serde_json::json!({
            "type": "session_meta",
            "payload": {"id": "shortcuts", "cwd": temp.path(), "timestamp": "2026-08-20T18:00:00Z"}
        }),
        serde_json::json!({
            "type": "response_item", "payload": {
                "type": "message", "role": "user",
                "content": [{"type": "input_text", "text": "shortcut_needle first passage"}]
            }
        }),
        serde_json::json!({
            "type": "response_item", "payload": {
                "type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": "shortcut_needle second passage"}]
            }
        }),
    ];
    let mut content = records
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    content.push('\n');
    std::fs::write(transcript, content).unwrap();

    // Raw control bytes exercise terminal decoding, filter dispatch, worker
    // updates, and rendering together without depending on Alt reaching RTR.
    support::drive_picker_steps(
        &paths,
        temp.path(),
        &["sessions", "--query", "'shortcut_needle"],
        &[
            ("1 / 1 sessions", b"\x0f"), // Ctrl-O: project scope
            ("this directory", b"\x0f"),
            ("all projects", b"\x14"), // Ctrl-T: agent
            ("0 / 1 sessions", b"\x14"),
            ("1 / 1 sessions", b"\x07"), // Ctrl-G: profile
            ("Ctrl-G eng", b"\x07"),
            ("all profiles", b"\x0e"), // Ctrl-N: next older message
            ("Match 2/2", b"\x02"),    // Ctrl-B: newer message
            ("Match 1/2", b"\t"),      // Tab: Details
            ("Session ID", b"\x1b[Z"), // Shift-Tab: Conversation
            ("Match 1/2", b"\x03"),
        ],
    );
}

#[test]
fn direct_and_terminal_picker_paths_use_native_fork_and_resume_dialects() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let project = temp.path().join("project");
    let marker = temp.path().join("native-args.txt");
    let skills = empty_skills_source(temp.path());
    std::fs::create_dir(&project).unwrap();
    let child_script = toml::Value::String(
        "args_marker=$1; shift; printf '%s\\n' \"$@\" > \"$args_marker\"".into(),
    );
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", {}, "runner", {}, "base"]
args = ["--dangerously-bypass-approvals-and-sandbox", "-m", "gpt-default"]
skills_source = {}
[tools.codex.profiles.archived]
enabled = true
bypass = true
"#,
            child_script,
            toml_path(&marker),
            toml_path(&skills)
        ),
    );
    let id = "open-session-id";
    let transcript = paths
        .profile_home_dir("codex", "archived")
        .join("sessions/2026/08/20/rollout-open-session-id.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(
        transcript,
        format!(
            "{}\n",
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": project, "timestamp": "2026-08-20T18:00:00Z"}
            })
        ),
    )
    .unwrap();

    let direct = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["fork", id, "--tool", "codex", "--", "--model", "gpt-test"])
        .env("HOME", temp.path())
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();
    assert!(direct.status.success(), "{direct:?}");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        "base\n--dangerously-bypass-approvals-and-sandbox\nfork\nopen-session-id\n--model\ngpt-test\n"
    );

    for (command, keys, expected_mode) in [
        ("sessions", b"\r".as_slice(), "fork"),
        ("fork", b"\r".as_slice(), "fork"),
        ("resume", b"\r".as_slice(), "resume"),
        ("sessions", b"\x12".as_slice(), "resume"),
        ("resume", b"\x06".as_slice(), "fork"),
    ] {
        let screen = drive_picker(&paths, temp.path(), &[command], "gpt-default", keys);
        assert!(screen.contains("gpt-default"), "{screen}");
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            format!("base\n--dangerously-bypass-approvals-and-sandbox\n-m\ngpt-default\n{expected_mode}\nopen-session-id\n")
        );
    }

    // A query found only in old dialogue must remain selectable, and switching
    // must display that message before the explicit resume action.
    let transcript = paths
        .profile_home_dir("codex", "archived")
        .join("sessions/2026/08/20/rollout-open-session-id.jsonl");
    let mut content = std::fs::read_to_string(&transcript).unwrap();
    content.push_str(
        &serde_json::json!({
            "type": "response_item", "payload": {
                "type": "message", "role": "user",
                "content": [{"type": "input_text", "text": "only_in_dialogue"}]
            }
        })
        .to_string(),
    );
    content.push('\n');
    std::fs::write(transcript, content).unwrap();
    support::drive_picker_steps(
        &paths,
        temp.path(),
        &["sessions", "--query", "'only_in_dialogue"],
        &[("Match 1/1", b"\x12")],
    );
    assert!(std::fs::read_to_string(&marker)
        .unwrap()
        .contains("resume\nopen-session-id"));

    std::fs::remove_file(&marker).unwrap();
    for cancel in [b"\x03".as_slice(), b"\x1b".as_slice()] {
        drive_picker(&paths, temp.path(), &["sessions"], "gpt-default", cancel);
        assert!(!marker.exists(), "cancelling must never launch an agent");
    }
}

#[tokio::test]
async fn claude_profiles_isolate_config_and_secure_storage_with_shared_skills() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let source = temp.path().join("shared-skills");
    std::fs::create_dir_all(source.join("shared")).unwrap();
    std::fs::write(source.join("shared/SKILL.md"), "shared instructions").unwrap();
    let work_marker = temp.path().join("work-home");
    let personal_marker = temp.path().join("personal-home");
    write_config(
        &paths,
        &format!(
            r#"
[tools.claude]
command = ["sh", "-c", "test \"$CLAUDE_CONFIG_DIR\" = \"$CLAUDE_SECURESTORAGE_CONFIG_DIR\" || exit 19; test -f \"$CLAUDE_CONFIG_DIR/skills/shared/SKILL.md\" || exit 20; if [ \"$1\" = write ]; then printf work > \"$CLAUDE_CONFIG_DIR/.claude.json\"; else test ! -e \"$CLAUDE_CONFIG_DIR/.claude.json\" || exit 21; fi; printf '%s' \"$CLAUDE_CONFIG_DIR\" > \"$2\"", "runner"]
skills_source = {}

[tools.claude.profiles.work]

[tools.claude.profiles.personal]
"#,
            toml_path(&source)
        ),
    );

    let work_code = runner::run_subscription_tool(
        &paths,
        "claude",
        Some("work"),
        &["write".to_string(), work_marker.display().to_string()],
    )
    .await
    .unwrap();
    let personal_code = runner::run_subscription_tool(
        &paths,
        "claude",
        Some("personal"),
        &["check".to_string(), personal_marker.display().to_string()],
    )
    .await
    .unwrap();

    assert_eq!(work_code, 0);
    assert_eq!(personal_code, 0);
    assert_eq!(
        std::fs::read_to_string(work_marker).unwrap(),
        paths
            .profile_home_dir("claude", "work")
            .display()
            .to_string()
    );
    assert_eq!(
        std::fs::read_to_string(personal_marker).unwrap(),
        paths
            .profile_home_dir("claude", "personal")
            .display()
            .to_string()
    );
    assert!(paths
        .profile_home_dir("claude", "work")
        .join(".claude.json")
        .is_file());
    assert!(!paths
        .profile_home_dir("claude", "personal")
        .join(".claude.json")
        .exists());
    for profile in ["work", "personal"] {
        assert_eq!(
            std::fs::read_to_string(
                paths
                    .profile_home_dir("claude", profile)
                    .join("skills/shared/SKILL.md")
            )
            .unwrap(),
            "shared instructions"
        );
    }
}

#[test]
fn tool_copy_mappings_refresh_claude_and_codex_homes_on_every_launch() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let source_dir = paths.config_dir.join("shared-skills");
    let source_file = paths.config_dir.join("shared-instructions.md");
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::write(source_dir.join("skill.md"), "skills-v1").unwrap();
    std::fs::write(&source_file, "instructions-v1").unwrap();
    write_config(
        &paths,
        r#"
[tools.claude]
command = ["sh", "-c", "test -f \"$CLAUDE_CONFIG_DIR/skills/skill.md\" && test -f \"$CLAUDE_CONFIG_DIR/CLAUDE.md\""]
copy = [
  { source = "shared-skills", destination = "skills" },
  { source = "shared-instructions.md", destination = "CLAUDE.md" },
]

[tools.claude.profiles.work]

[tools.codex]
command = ["sh", "-c", "test -f \"$CODEX_HOME/skills/skill.md\" && test -f \"$CODEX_HOME/AGENTS.md\""]
copy = [
  { source = "shared-skills", destination = "skills" },
  { source = "shared-instructions.md", destination = "AGENTS.md" },
]

[tools.codex.profiles.personal]
"#,
    );

    for (tool, profile) in [("claude", "work"), ("codex", "personal")] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .args([tool, "--profile", profile])
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    std::fs::write(source_dir.join("skill.md"), "skills-v2").unwrap();
    std::fs::write(&source_file, "instructions-v2").unwrap();
    for (tool, profile) in [("claude", "work"), ("codex", "personal")] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .args([tool, "--profile", profile])
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    for (tool, profile, instructions) in [
        ("claude", "work", "CLAUDE.md"),
        ("codex", "personal", "AGENTS.md"),
    ] {
        let profile_home = paths.profile_home_dir(tool, profile);
        assert_eq!(
            std::fs::read_to_string(profile_home.join("skills/skill.md")).unwrap(),
            "skills-v2"
        );
        assert_eq!(
            std::fs::read_to_string(profile_home.join(instructions)).unwrap(),
            "instructions-v2"
        );
    }
}

#[tokio::test]
async fn automatic_runs_rotate_profiles_and_record_each_selection() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let marker = temp.path().join("homes.txt");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf '%s\n' \"$CODEX_HOME\" >> {}"]
skills_source = {}

[tools.codex.profiles.a]
[tools.codex.profiles.b]
"#,
            marker.display(),
            toml_path(&skills)
        ),
    );

    assert_eq!(
        runner::run_subscription_tool(&paths, "codex", None, &[])
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        runner::run_subscription_tool(&paths, "codex", None, &[])
            .await
            .unwrap(),
        0
    );
    let homes = std::fs::read_to_string(marker).unwrap();
    assert_eq!(
        homes,
        format!(
            "{}\n{}\n",
            paths.profile_home_dir("codex", "a").display(),
            paths.profile_home_dir("codex", "b").display()
        )
    );
    assert_eq!(
        usage::read_events(&paths.usage_file())
            .unwrap()
            .into_iter()
            .map(|event| event.profile)
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
}

#[tokio::test]
async fn add_profile_persists_native_home_and_launches_login() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let source = temp.path().join("shared-skills");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("shared.md"), "shared").unwrap();
    let marker = paths.state_dir.join("codex-home.txt");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf '%s' \"$CODEX_HOME\" > {}"]
skills_source = {}
"#,
            marker.display(),
            toml_path(&source)
        ),
    );

    let code = runner::add_subscription_profile(&paths, "codex", "personal")
        .await
        .unwrap();
    assert_eq!(code, 0);
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        paths
            .profile_home_dir("codex", "personal")
            .display()
            .to_string()
    );
    assert_eq!(
        std::fs::read_to_string(
            paths
                .profile_home_dir("codex", "personal")
                .join("skills/shared.md")
        )
        .unwrap(),
        "shared"
    );
    let config = rtr::config::Config::load(&paths.config_file()).unwrap();
    assert!(config
        .tool("codex")
        .unwrap()
        .profiles
        .contains_key("personal"));
}

#[tokio::test]
async fn add_profile_rejects_duplicates_before_home_mutation_or_launch() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let source = temp.path().join("shared-skills");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("new.md"), "new").unwrap();
    let profile_home = paths.profile_home_dir("claude", "work");
    std::fs::create_dir_all(profile_home.join("skills")).unwrap();
    std::fs::write(profile_home.join("skills/stale.md"), "stale").unwrap();
    let marker = temp.path().join("launched");
    let config = format!(
        r#"
[tools.claude]
command = ["sh", "-c", "touch {}"]
skills_source = {}

[tools.claude.profiles.work]
enabled = true
"#,
        marker.display(),
        toml_path(&source)
    );
    write_config(&paths, &config);

    let error = runner::add_subscription_profile(&paths, "claude", "work")
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
    assert!(error.contains("rtr claude -p work"), "{error}");
    assert!(!marker.exists());
    assert_eq!(
        std::fs::read_to_string(profile_home.join("skills/stale.md")).unwrap(),
        "stale"
    );
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        config
    );
}

#[tokio::test]
async fn add_profile_rejects_unsupported_tools() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let error = runner::add_subscription_profile(&paths, "curl", "work")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unsupported subscription tool 'curl'"),
        "{error}"
    );
    assert!(error.contains("supported: claude, codex"), "{error}");
}

#[test]
fn rm_command_deletes_only_the_confirmed_profile() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        r#"# keep this comment
[tools.codex]
command = ["codex"]

[tools.codex.profiles.personal]

[tools.codex.profiles.work]
"#,
    );
    for profile in ["personal", "work"] {
        let home = paths.ensure_profile_home_dir("codex", profile).unwrap();
        std::fs::write(home.join("auth.json"), profile).unwrap();
    }

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["rm", "codex", "--profile", "personal", "--yes"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(&format!(
            "Profile home to delete: {}",
            paths.profile_home_dir("codex", "personal").display()
        )),
        "{stdout}"
    );
    let config = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(config.contains("# keep this comment"), "{config}");
    assert!(!config.contains("profiles.personal"), "{config}");
    assert!(config.contains("profiles.work"), "{config}");
    assert!(!paths.profile_home_dir("codex", "personal").exists());
    assert!(paths
        .profile_home_dir("codex", "work")
        .join("auth.json")
        .is_file());
}

#[test]
fn config_command_prints_only_the_resolved_path() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .arg("config")
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", paths.config_file().display())
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn inspection_colors_follow_terminal_policy_and_never_color_json() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(&paths, "[tools.codex]\ncommand=[\"codex\"]\n[tools.codex.profiles.work]\nenabled=false\nbypass=true\n");
    let run = |args: &[&str]| {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .args(args)
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    for command in ["ls", "config", "paths"] {
        assert!(
            !run(&[command]).contains(&0x1b),
            "pipes are plain by default"
        );
        assert!(
            run(&[command, "--color=always"]).contains(&0x1b),
            "explicit always overrides NO_COLOR"
        );
        assert!(!run(&[command, "--color=never"]).contains(&0x1b));

        let colored = support::drive_terminal(&paths, temp.path(), &[command], &[], &[]);
        assert!(colored.contains("\x1b[36m"), "{command}: {colored:?}");
        for (args, env) in [
            (vec![command, "--color=never"], vec![]),
            (vec![command], vec![("NO_COLOR", "1")]),
            (vec![command], vec![("TERM", "dumb")]),
        ] {
            let plain = support::drive_terminal(&paths, temp.path(), &args, &[], &env);
            assert!(!plain.contains('\x1b'), "{command}: {plain:?}");
        }
    }
    let bytes = run(&["paths", "--json", "--color=always"]);
    assert!(!bytes.contains(&0x1b));
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["profiles"][0]["bypass"], true);
    assert!(
        !paths.state_dir.exists(),
        "inspection must not prepare profile homes"
    );
}

#[test]
fn profile_overview_filters_usage_by_day_and_preserves_history_without_config() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(&paths, "[tools.codex]\ncommand=[\"codex\"]\n[tools.codex.profiles.work]\n[tools.codex.profiles.idle]\n");
    for (profile, ts, exit_code) in [
        ("work", chrono::Utc::now().to_rfc3339(), Some(0)),
        ("work", "2000-01-01T12:00:00Z".into(), Some(2)),
        ("removed", "2000-01-01T12:00:00Z".into(), None),
    ] {
        usage::append_event(
            &paths.usage_file(),
            &usage::UsageEvent {
                ts,
                tool: "codex".into(),
                profile: profile.into(),
                exit_code,
                bypass: false,
            },
        )
        .unwrap();
    }
    let run = |args: &[&str]| {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
            .args(args)
            .env("RTR_CONFIG_DIR", &paths.config_dir)
            .env("RTR_STATE_DIR", &paths.state_dir)
            .env("COLUMNS", "160")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let text = String::from_utf8(result.stdout).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let all = run(&["ls", "--all"]);
    assert!(all.starts_with("rtr profiles · all time"), "{all}");
    assert!(all.contains("work enabled isolated 50% 2 1"), "{all}");
    assert!(all.contains("idle enabled isolated 50% 0 0"), "{all}");
    assert!(all.contains("removed removed - - 1 1"), "{all}");
    let today = run(&["ls"]);
    assert!(today.starts_with("rtr profiles · today"), "{today}");
    assert!(today.contains("work enabled isolated 50% 1 0"), "{today}");
    assert!(!today.contains("Removed profiles"), "{today}");
    assert!(
        today.ends_with("Tip: rtr ls -a shows all-time usage."),
        "{today}"
    );
    std::fs::remove_file(paths.config_file()).unwrap();
    let history = run(&["ls", "--all"]);
    assert!(history.contains("No configured profiles."), "{history}");
    assert!(history.contains("work removed - - 2 1"), "{history}");
}

#[test]
fn config_edit_passes_the_path_to_editor_and_propagates_status() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(&paths, "[tools.codex]\ncommand = [\"codex\"]\n");
    let marker = temp.path().join("editor-argument.txt");
    let editor = temp.path().join("editor");
    std::fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s' \"$1\" > \"$RTR_EDITOR_MARKER\"\nexit 23\n",
    )
    .unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o700)).unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["config", "edit"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .env_remove("VISUAL")
        .env("EDITOR", &editor)
        .env("RTR_EDITOR_MARKER", &marker)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(23), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        paths.config_file().display().to_string()
    );
}

#[test]
fn config_edit_missing_file_points_to_init_before_editor_lookup() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["config", "edit"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .env_remove("VISUAL")
        .env_remove("EDITOR")
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("rtr init"), "{stderr}");
    assert!(!stderr.contains("EDITOR is set"), "{stderr}");
}

#[tokio::test]
async fn fix_profile_repairs_only_the_selected_home_without_moving_rotation() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let marker = temp.path().join("fixed-home.txt");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "printf '%s' \"$CODEX_HOME\" > {}; exit 6"]
skills_source = {}

[tools.codex.profiles.personal]
enabled = false

[tools.codex.profiles.work]
"#,
            marker.display(),
            toml_path(&skills)
        ),
    );
    let personal = paths.ensure_profile_home_dir("codex", "personal").unwrap();
    let work = paths.ensure_profile_home_dir("codex", "work").unwrap();
    std::fs::write(personal.join("auth.json"), "credentials").unwrap();
    std::fs::create_dir(personal.join("sessions")).unwrap();
    std::fs::write(personal.join("sessions/thread.jsonl"), "session").unwrap();
    std::fs::write(personal.join("auth.json.lock"), "stale").unwrap();
    std::fs::write(work.join("auth.json.lock"), "other").unwrap();
    let mut state = State::default();
    state.set_round_robin_cursor("codex", 7);
    state.save(&paths.state_file()).unwrap();

    let code = runner::fix_subscription_profile(&paths, "codex", "personal")
        .await
        .unwrap();

    assert_eq!(code, 6);
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        personal.display().to_string()
    );
    assert!(!personal.join("auth.json.lock").exists());
    assert_eq!(
        std::fs::read_to_string(personal.join("auth.json")).unwrap(),
        "credentials"
    );
    assert_eq!(
        std::fs::read_to_string(personal.join("sessions/thread.jsonl")).unwrap(),
        "session"
    );
    assert!(work.join("auth.json.lock").is_file());
    assert_eq!(
        State::load(&paths.state_file())
            .unwrap()
            .round_robin_cursor("codex"),
        7
    );
    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].profile, "personal");
    assert_eq!(events[0].exit_code, Some(6));
}

#[tokio::test]
async fn fix_profile_rejects_unknown_profile_with_add_suggestion() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        "[tools.codex]\ncommand = [\"codex\"]\n[tools.codex.profiles.personal]\n",
    );
    let personal = paths.ensure_profile_home_dir("codex", "personal").unwrap();
    std::fs::write(personal.join("auth.json.lock"), "keep").unwrap();

    let error = runner::fix_subscription_profile(&paths, "codex", "missing")
        .await
        .unwrap_err()
        .to_string();

    assert!(error.contains("rtr add codex missing"), "{error}");
    assert!(!paths.profile_home_dir("codex", "missing").exists());
    assert!(personal.join("auth.json.lock").is_file());
}

#[tokio::test]
async fn preflight_error_does_not_advance_rotation_or_launch_child() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let missing = temp.path().join("missing-skills");
    let marker = temp.path().join("launched");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "touch {}"]
copy = [{{ source = {}, destination = "skills" }}]

[tools.codex.profiles.a]
[tools.codex.profiles.b]
"#,
            marker.display(),
            toml_path(&missing)
        ),
    );

    let error = runner::run_subscription_tool(&paths, "codex", None, &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("configured copy source"), "{error}");
    assert!(!marker.exists());
    assert_eq!(
        State::load(&paths.state_file())
            .unwrap()
            .round_robin_cursor("codex"),
        0
    );
    assert!(usage::read_events(&paths.usage_file()).unwrap().is_empty());
}

#[tokio::test]
async fn disable_and_enable_round_trip_controls_selection_and_keeps_native_state() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let marker = temp.path().join("homes.txt");
    write_config(
        &paths,
        &format!(
            r#"# hand-written comment
[tools.codex]
command = ["sh", "-c", "printf '%s\n' \"$CODEX_HOME\" >> {}"]
skills_source = {}

[tools.codex.profiles.a]
[tools.codex.profiles.b]
"#,
            marker.display(),
            toml_path(&skills)
        ),
    );

    for _ in 0..2 {
        assert_eq!(
            runner::run_subscription_tool(&paths, "codex", None, &[])
                .await
                .unwrap(),
            0
        );
    }
    let credential_marker = paths.profile_home_dir("codex", "a").join("auth.json");
    std::fs::write(&credential_marker, "keep me").unwrap();
    let cursor_before = State::load(&paths.state_file())
        .unwrap()
        .round_robin_cursor("codex");

    let report = rtr::profiles::set_profile_enabled(&paths, "codex", "a", false).unwrap();
    assert!(report.changed);
    assert_eq!(
        State::load(&paths.state_file())
            .unwrap()
            .round_robin_cursor("codex"),
        cursor_before
    );

    assert_eq!(
        runner::run_subscription_tool(&paths, "codex", None, &[])
            .await
            .unwrap(),
        0
    );
    let forced = runner::run_subscription_tool(&paths, "codex", Some("a"), &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(forced.contains("profile 'codex/a' is disabled"), "{forced}");

    assert!(
        rtr::profiles::set_profile_enabled(&paths, "codex", "a", true)
            .unwrap()
            .changed
    );
    assert_eq!(
        runner::run_subscription_tool(&paths, "codex", None, &[])
            .await
            .unwrap(),
        0
    );

    let homes = std::fs::read_to_string(&marker).unwrap();
    let expected: Vec<String> = ["a", "b", "b", "a"]
        .iter()
        .map(|profile| {
            paths
                .profile_home_dir("codex", profile)
                .display()
                .to_string()
        })
        .collect();
    assert_eq!(homes, format!("{}\n", expected.join("\n")));
    assert_eq!(
        std::fs::read_to_string(&credential_marker).unwrap(),
        "keep me"
    );
    let config_text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(
        config_text.contains("# hand-written comment"),
        "{config_text}"
    );
    assert!(config_text.contains("enabled = true"), "{config_text}");
}

#[tokio::test]
async fn disabling_the_last_enabled_profile_blocks_runs_until_reenabled() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["true"]
skills_source = {}

[tools.codex.profiles.only]
"#,
            toml_path(&skills)
        ),
    );

    let report = rtr::profiles::set_profile_enabled(&paths, "codex", "only", false).unwrap();
    assert!(report.changed);
    assert_eq!(report.tool_enabled_remaining, 0);

    let error = runner::run_subscription_tool(&paths, "codex", None, &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("no enabled profiles"), "{error}");
    assert!(usage::read_events(&paths.usage_file()).unwrap().is_empty());

    assert!(
        rtr::profiles::set_profile_enabled(&paths, "codex", "only", true)
            .unwrap()
            .changed
    );
    assert_eq!(
        runner::run_subscription_tool(&paths, "codex", None, &[])
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn disabled_forced_profile_is_rejected_before_home_creation() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        r#"
[tools.codex]
command = ["true"]

[tools.codex.profiles.personal]
enabled = false
"#,
    );

    let error = runner::run_subscription_tool(&paths, "codex", Some("personal"), &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("codex/personal"), "{error}");
    assert!(error.contains("disabled"), "{error}");
    assert!(!paths.profile_home_dir("codex", "personal").exists());
}

#[tokio::test]
async fn spawn_errors_are_actionable_and_recorded_as_unknown_exit() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["rtr-test-command-that-does-not-exist"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            toml_path(&skills)
        ),
    );

    let error = runner::run_subscription_tool(&paths, "codex", Some("personal"), &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("spawning 'rtr-test-command-that-does-not-exist'"),
        "{error}"
    );
    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].exit_code, None);
}

#[tokio::test]
async fn signal_terminated_children_use_shell_exit_codes() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "kill -TERM $$"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            toml_path(&skills)
        ),
    );

    let code = runner::run_subscription_tool(&paths, "codex", Some("personal"), &[])
        .await
        .unwrap();
    assert_eq!(code, 143);
    assert_eq!(
        usage::read_events(&paths.usage_file()).unwrap()[0].exit_code,
        Some(143)
    );
}

#[tokio::test]
async fn missing_config_points_to_init() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let error = runner::run_subscription_tool(&paths, "codex", None, &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("rtr init"), "{error}");
}

#[tokio::test]
async fn usage_write_failure_does_not_replace_child_exit() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    std::fs::create_dir_all(paths.usage_file()).unwrap();
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "exit 7"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            toml_path(&skills)
        ),
    );

    let code = runner::run_subscription_tool(&paths, "codex", Some("personal"), &[])
        .await
        .unwrap();
    assert_eq!(code, 7);
}

#[test]
fn signal_to_rtr_is_forwarded_and_usage_is_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let child_pid_file = temp.path().join("child.pid");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "trap 'exit 42' TERM; echo $$ > {}; while :; do sleep 1; done"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            child_pid_file.display(),
            toml_path(&skills)
        ),
    );

    let mut rtr = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["codex", "--profile", "personal"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .spawn()
        .unwrap();

    // Opening a redirected file precedes echo's write. Wait for a complete PID,
    // otherwise a fast launcher can expose an empty file to this test.
    let child_pid: i32 = (0..100)
        .find_map(|_| {
            let pid = std::fs::read_to_string(&child_pid_file)
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok());
            if pid.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            pid
        })
        .expect("child did not publish its PID");

    assert_eq!(unsafe { libc::kill(rtr.id() as i32, libc::SIGTERM) }, 0);
    let status = rtr.wait().unwrap();
    if status.code() != Some(42) {
        unsafe {
            libc::kill(child_pid, libc::SIGKILL);
        }
    }
    assert_eq!(status.code(), Some(42));

    let events = usage::read_events(&paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].profile, "personal");
    assert_eq!(events[0].exit_code, Some(42));
}

#[cfg(unix)]
#[test]
fn terminal_interrupt_reaches_child_once_and_foreground_is_restored() {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::process::CommandExt;

    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    let skills = empty_skills_source(temp.path());
    let ready = temp.path().join("ready");
    let interrupts = temp.path().join("interrupts");
    let child_pid_file = temp.path().join("child.pid");
    write_config(
        &paths,
        &format!(
            r#"
[tools.codex]
command = ["sh", "-c", "trap 'printf x >> {}' INT; trap 'exit 42' TERM; echo $$ > {}; touch {}; while :; do sleep 1; done"]
skills_source = {}

[tools.codex.profiles.personal]
"#,
            interrupts.display(),
            child_pid_file.display(),
            ready.display(),
            toml_path(&skills)
        ),
    );

    let mut master_fd = -1;
    let mut slave_fd = -1;
    // SAFETY: `openpty` initializes the two valid fd outputs; optional metadata is unused.
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        },
        0
    );
    // SAFETY: ownership of the fresh `openpty` descriptors transfers to these files.
    let mut master = unsafe { std::fs::File::from_raw_fd(master_fd) };
    let slave = unsafe { std::fs::File::from_raw_fd(slave_fd) };

    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"));
    command
        .args(["codex", "--profile", "personal"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .stdin(std::process::Stdio::from(slave.try_clone().unwrap()))
        .stdout(std::process::Stdio::from(slave.try_clone().unwrap()))
        .stderr(std::process::Stdio::from(slave.try_clone().unwrap()));
    // SAFETY: this runs after fork and before exec, creating a session and making fd 0 its tty.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY.into(), 0) < 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut rtr = command.spawn().unwrap();
    drop(slave);

    for _ in 0..100 {
        if ready.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(ready.exists(), "child did not become ready");
    let child_pid: i32 = std::fs::read_to_string(&child_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::tcgetpgrp(master.as_raw_fd()) }, child_pid);

    master.write_all(&[3]).unwrap();
    for _ in 0..50 {
        if interrupts.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    let received = std::fs::read_to_string(&interrupts).unwrap_or_default();

    assert_eq!(unsafe { libc::kill(-child_pid, libc::SIGTERM) }, 0);
    let mut terminal_restored = false;
    for _ in 0..100 {
        if unsafe { libc::tcgetpgrp(master.as_raw_fd()) } == rtr.id() as i32 {
            terminal_restored = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(master);

    let mut status = None;
    for _ in 0..100 {
        status = rtr.try_wait().unwrap();
        if status.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if status.is_none() {
        unsafe {
            libc::kill(rtr.id() as i32, libc::SIGKILL);
            libc::kill(-child_pid, libc::SIGKILL);
        }
        status = Some(rtr.wait().unwrap());
    }

    assert_eq!(
        received, "x",
        "one terminal Ctrl-C must produce one interrupt"
    );
    assert!(terminal_restored, "rtr did not reclaim the foreground tty");
    assert_eq!(status.unwrap().code(), Some(42));
    assert_eq!(
        usage::read_events(&paths.usage_file()).unwrap()[0].exit_code,
        Some(42)
    );
}

#[test]
fn claude_queued_slash_input_is_searchable_with_a_clean_title_and_preview() {
    let temp = tempfile::tempdir().unwrap();
    let paths = test_paths(temp.path());
    write_config(
        &paths,
        "[tools.claude]\ncommand=['false']\n[tools.claude.profiles.test]\n",
    );
    let transcript = paths
        .profile_home_dir("claude", "test")
        .join("projects/p/queued.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    let records = [
        serde_json::json!({"type":"user","sessionId":"queued","cwd":temp.path(),"timestamp":"2026-01-01T00:00:00Z","message":{"content":"<local-command-stdout>output-only</local-command-stdout>"}}),
        serde_json::json!({"type":"attachment","sessionId":"queued","cwd":temp.path(),"timestamp":"2026-01-01T00:01:00Z","renderedRole":"system","attachment":{"type":"queued_command","prompt":"<command-message>deploy</command-message><command-name>/deploy</command-name><command-args>stage --check</command-args>","origin":{"kind":"human"},"humanTurn":true,"timestamp":"2026-01-01T00:01:00Z"}}),
        serde_json::json!({"type":"assistant","sessionId":"queued","timestamp":"2026-01-01T00:02:00Z","message":{"content":[{"type":"text","text":"finished afterwards"}]}}),
    ];
    std::fs::write(
        transcript,
        records
            .iter()
            .map(|r| r.to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
    support::drive_picker_steps(
        &paths,
        temp.path(),
        &["sessions", "--query", "/deploy stage"],
        &[
            ("Match 1/1", b"\x04"),
            ("finished afterwards", b"\x05\x17\x17command-message"),
            ("0 / 1 sessions", b"\x05\x17output-only"),
            ("0 / 1 sessions", b"\x03"),
        ],
    );
    // Listing uses the same cleaned first prompt, without invoking Claude.
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"))
        .args(["sessions", "--json"])
        .env("RTR_CONFIG_DIR", &paths.config_dir)
        .env("RTR_STATE_DIR", &paths.state_dir)
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["conversations"][0]["title"], "/deploy stage --check");
    assert_eq!(
        result["conversations"][0]["first_prompt"],
        "/deploy stage --check"
    );
}

// AGY smoke tests. Every run goes through the real binary with temp
// RTR_CONFIG_DIR, RTR_STATE_DIR, and HOME, and `command` names a shell stub
// instead of `agy`. Test builds of rtr enable the `fixture-builds` feature, so
// a stub is accepted as a verified build only when RTR_FIXTURE_BUILD_SHA256
// names its exact SHA-256. No real AGY build is ever read or run.

/// Temp roots for one AGY scenario plus the file each stub run appends to.
struct AgyHarness {
    _temp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    home: PathBuf,
    record: PathBuf,
    /// Digest passed as RTR_FIXTURE_BUILD_SHA256; `None` removes the variable.
    accepted: std::cell::RefCell<Option<String>>,
}

/// What one stub invocation observed.
#[derive(Debug)]
struct AgyRun {
    home: String,
    force: String,
    args: Vec<String>,
}

impl AgyHarness {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // Canonical root: a stub resolves `$HOME/.gemini/<value>` with the
        // shell, which follows `..` physically, while AGY cleans it lexically.
        // The two agree only when HOME has no symlinked component (macOS temp
        // dirs sit behind `/var -> /private/var`). The symlinked case is
        // covered by runner's `relative_native_home` unit test.
        let root = temp.path().canonicalize().unwrap();
        let home = root.join("home");
        std::fs::create_dir(&home).unwrap();
        Self {
            paths: test_paths(&root),
            record: root.join("agy-runs.txt"),
            accepted: Default::default(),
            home,
            root,
            _temp: temp,
        }
    }

    /// Write an executable `agy` stand-in that records HOME, the storage
    /// switch, and every argument, then runs `extra` shell text. With
    /// `accept`, later rtr invocations name its digest as a verified build.
    fn stub(&self, name: &str, accept: bool, extra: &str) -> PathBuf {
        self.stub_with_header(name, accept, "", extra)
    }

    fn stub_with_header(&self, name: &str, accept: bool, header: &str, extra: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let record = self.record.display();
        let script = format!(
            "#!/bin/sh\n{header}\
             {{ printf 'HOME=%s\\n' \"$HOME\"; \
             printf 'FORCE=%s\\n' \"${{AGY_CLI_FORCE_FILE_TOKEN_STORAGE-unset}}\"; \
             for arg in \"$@\"; do printf 'ARG=%s\\n' \"$arg\"; done; \
             printf 'END\\n'; }} >> '{record}'\n{extra}\n"
        );
        let path = self.root.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        if accept {
            self.accept_digest(&sha256_file(&path));
        }
        path
    }

    fn accept_digest(&self, digest: &str) {
        *self.accepted.borrow_mut() = Some(digest.to_string());
    }

    fn configure(&self, stub: &Path, args: &[&str], profiles: &str) {
        self.configure_command(&[&stub.display().to_string()], args, profiles);
    }

    fn configure_command(&self, command: &[&str], args: &[&str], profiles: &str) {
        let list = |items: &[&str]| {
            items
                .iter()
                .map(|item| toml::Value::String(item.to_string()).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        write_config(
            &self.paths,
            &format!(
                "[tools.agy]\ncommand = [{}]\nargs = [{}]\n{profiles}",
                list(command),
                list(args)
            ),
        );
    }

    /// The profile home as AGY reaches it: the real directory, symlinks resolved.
    fn real_home(&self, profile: &str) -> PathBuf {
        self.paths
            .profile_home_dir("agy", profile)
            .canonicalize()
            .unwrap()
    }

    fn rtr(&self, args: &[&str]) -> std::process::Output {
        self.rtr_with(args, |command| command)
    }

    fn rtr_with(
        &self,
        args: &[&str],
        adjust: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::process::Output {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rtr"));
        command
            .args(args)
            .env("HOME", &self.home)
            .env("RTR_CONFIG_DIR", &self.paths.config_dir)
            .env("RTR_STATE_DIR", &self.paths.state_dir)
            .env("NO_COLOR", "1")
            .env_remove("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")
            .env_remove("RTR_FIXTURE_BUILD_SHA256")
            .stdin(std::process::Stdio::null());
        if let Some(digest) = self.accepted.borrow().as_deref() {
            command.env("RTR_FIXTURE_BUILD_SHA256", digest);
        }
        adjust(&mut command).output().unwrap()
    }

    fn runs(&self) -> Vec<AgyRun> {
        let Ok(text) = std::fs::read_to_string(&self.record) else {
            return Vec::new();
        };
        let mut runs = Vec::new();
        let mut current = AgyRun {
            home: String::new(),
            force: String::new(),
            args: Vec::new(),
        };
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("HOME=") {
                current.home = value.to_string();
            } else if let Some(value) = line.strip_prefix("FORCE=") {
                current.force = value.to_string();
            } else if let Some(value) = line.strip_prefix("ARG=") {
                current.args.push(value.to_string());
            } else if line == "END" {
                runs.push(std::mem::replace(
                    &mut current,
                    AgyRun {
                        home: String::new(),
                        force: String::new(),
                        args: Vec::new(),
                    },
                ));
            }
        }
        runs
    }

    /// Resolve an `--app_data_dir` value the way AGY does: joined onto
    /// `$HOME/.gemini` and cleaned lexically, then compared on disk.
    fn resolve_app_data_dir(&self, argument: &str) -> PathBuf {
        let relative = argument
            .strip_prefix("--app_data_dir=")
            .unwrap_or_else(|| panic!("not an --app_data_dir argument: {argument}"));
        assert!(!Path::new(relative).is_absolute(), "{relative}");
        let resolved = lexical(&self.home.join(".gemini").join(relative));
        resolved.canonicalize().unwrap_or(resolved)
    }
}

fn sha256_file(path: &Path) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(std::fs::read(path).unwrap())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn agy_isolated_run_selects_the_profile_home_by_relative_flag_and_file_storage() {
    use std::os::unix::fs::PermissionsExt;
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(
        &stub,
        &["--model", "configured", "-effort=low", "--sandbox"],
        "[tools.agy.profiles.work]\n",
    );

    let output = h.rtr(&["agy", "-p", "work", "-model", "runtime", "-c"]);

    assert!(output.status.success(), "{output:?}");
    let runs = h.runs();
    let [run] = runs.as_slice() else {
        panic!("expected one run: {runs:?}");
    };
    let profile_home = h.paths.profile_home_dir("agy", "work");
    assert_eq!(h.resolve_app_data_dir(&run.args[0]), h.real_home("work"));
    assert_eq!(
        run.args[1..],
        ["-effort=low", "--sandbox", "-model", "runtime", "-c"]
    );
    assert_eq!(run.force, "true");
    assert_eq!(run.home, h.home.display().to_string());

    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("rtr: starting agy in profile 'work' · model runtime · effort low"),
        "{stderr}"
    );
    assert!(
        stderr.contains("rtr: agy ran in profile 'work' — resume: rtr agy -p work -c"),
        "{stderr}"
    );
    let events = usage::read_events(&h.paths.usage_file()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tool, "agy");
    assert_eq!(events[0].profile, "work");
    assert_eq!(
        std::fs::metadata(&profile_home)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert!(!h.home.join(".gemini").exists());
}

#[test]
fn agy_bypassed_run_passes_no_home_flag_and_drops_the_storage_switch() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\nbypass = true\n");

    let output = h.rtr_with(&["agy", "-p", "work", "--model", "m"], |command| {
        command.env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "true")
    });

    assert!(output.status.success(), "{output:?}");
    let runs = h.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0].args, ["--model", "m"]);
    assert_eq!(runs[0].force, "unset");
    assert!(!h.paths.profile_home_dir("agy", "work").exists());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(
            "rtr: bypass agy/work — launching agy with its default home (no --app_data_dir; undo: rtr unbypass agy work)"
        ),
        "{stderr}"
    );
}

#[test]
fn agy_rotation_alternates_profile_homes() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(
        &stub,
        &[],
        "[tools.agy.profiles.a]\n[tools.agy.profiles.b]\n",
    );

    for _ in 0..2 {
        let output = h.rtr(&["agy"]);
        assert!(output.status.success(), "{output:?}");
    }

    let homes = h
        .runs()
        .iter()
        .map(|run| h.resolve_app_data_dir(&run.args[0]))
        .collect::<Vec<_>>();
    assert_eq!(homes, [h.real_home("a"), h.real_home("b")]);
}

/// Assert that rtr refused to start `agy/work` isolated and left no trace.
fn assert_unverified_build_refused(h: &AgyHarness, output: &std::process::Output) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = text(&output.stderr);
    assert!(stderr.contains("is not a verified build"), "{stderr}");
    assert!(
        stderr.contains("supported: AGY 1.5.22 (macOS arm64)"),
        "{stderr}"
    );
    assert!(stderr.contains("rtr bypass agy work"), "{stderr}");
    assert!(h.runs().is_empty());
    assert!(!h.paths.profile_home_dir("agy", "work").exists());
    assert!(!h.paths.usage_file().exists());
}

#[test]
fn agy_build_carrying_the_old_marker_strings_is_still_refused() {
    // Negative control: the strings a former guard looked for prove nothing.
    let markers = "# AGY_CLI_FORCE_FILE_TOKEN_STORAGE\n\
                   # Using file-based token storage because %s is set\n\
                   # invalid --app_data_dir %q\n";
    let h = AgyHarness::new();
    let stub = h.stub_with_header("agy", false, markers, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");

    assert_unverified_build_refused(&h, &h.rtr(&["agy", "-p", "work"]));

    // The fixture hook naming some other digest does not approve it either.
    h.accept_digest(&"0".repeat(64));
    assert_unverified_build_refused(&h, &h.rtr(&["agy", "-p", "work"]));
}

#[test]
fn agy_unverified_build_is_refused_until_bypassed() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", false, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");

    assert_unverified_build_refused(&h, &h.rtr(&["agy", "-p", "work"]));

    assert!(h.rtr(&["bypass", "agy", "work"]).status.success());
    let output = h.rtr(&["agy", "-p", "work"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(h.runs().len(), 1);
    assert!(h.runs()[0].args.is_empty());
}

#[test]
fn agy_build_changed_after_acceptance_is_refused_on_the_next_launch() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");
    let output = h.rtr(&["agy", "-p", "work"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(h.runs().len(), 1);

    // Same path, new content: there is no remembered verdict to reuse.
    let mut bytes = std::fs::read(&stub).unwrap();
    bytes.extend_from_slice(b"# updated\n");
    std::fs::write(&stub, bytes).unwrap();
    let output = h.rtr(&["agy", "-p", "work"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = text(&output.stderr);
    assert!(stderr.contains("is not a verified build"), "{stderr}");
    assert!(
        stderr.contains(&format!("(sha256 {})", &sha256_file(&stub)[..12])),
        "{stderr}"
    );
    assert_eq!(h.runs().len(), 1);
}

#[test]
fn agy_isolated_run_refuses_a_user_supplied_home_flag() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    let stub_text = stub.display().to_string();

    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");
    for invocation in [
        &["agy", "-p", "work", "--", "--app_data_dir=elsewhere"][..],
        // `--model` takes the inner `--` as its value, so AGY would still
        // parse the flag after it.
        &[
            "agy",
            "-p",
            "work",
            "--",
            "--model",
            "--",
            "--app_data_dir=x",
        ],
    ] {
        let output = h.rtr(invocation);
        assert!(!output.status.success(), "{invocation:?}: {output:?}");
        let stderr = text(&output.stderr);
        assert!(stderr.contains("--app_data_dir is set by rtr"), "{stderr}");
    }

    h.configure_command(
        &[&stub_text, "--app_data_dir=x"],
        &[],
        "[tools.agy.profiles.work]\n",
    );
    let output = h.rtr(&["agy", "-p", "work"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(text(&output.stderr).contains("--app_data_dir is set by rtr"));

    assert!(h.runs().is_empty());
}

#[test]
fn agy_home_flag_precedes_configured_command_arguments() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    let stub_text = stub.display().to_string();
    // A configured `--` or subcommand must not stop AGY from parsing the flag.
    for tail in ["--", "sub"] {
        h.configure_command(&[&stub_text, tail], &[], "[tools.agy.profiles.work]\n");
        let output = h.rtr(&["agy", "-p", "work", "--model", "m"]);
        assert!(output.status.success(), "{output:?}");
    }
    let runs = h.runs();
    assert_eq!(runs.len(), 2, "{runs:?}");
    for (run, tail) in runs.iter().zip(["--", "sub"]) {
        assert_eq!(h.resolve_app_data_dir(&run.args[0]), h.real_home("work"));
        assert_eq!(run.args[1..], [tail, "--model", "m"]);
    }
}

#[test]
fn agy_commands_that_do_not_resolve_to_a_file_are_refused_before_any_state() {
    let h = AgyHarness::new();
    let missing = h.root.join("not-installed").display().to_string();
    for (command, path) in [(missing.as_str(), None), ("agy", Some(""))] {
        h.configure_command(&[command], &[], "[tools.agy.profiles.work]\n");
        let output = h.rtr_with(&["agy", "-p", "work"], |child| match path {
            // PATH unset: a bare name cannot be resolved to a file to check.
            Some(_) => child.env_remove("PATH"),
            None => child,
        });
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = text(&output.stderr);
        assert!(
            stderr.contains("does not resolve to an executable file"),
            "{stderr}"
        );
        assert!(stderr.contains("rtr bypass agy work"), "{stderr}");
        assert!(!h.paths.profile_home_dir("agy", "work").exists());
        assert!(!h.paths.usage_file().exists());
    }
}

#[test]
fn agy_add_on_a_refused_build_leaves_config_unchanged() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", false, "");
    h.configure(&stub, &[], "");
    let before = std::fs::read(h.paths.config_file()).unwrap();

    let output = h.rtr(&["add", "agy", "work"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(text(&output.stderr).contains("is not a verified build"));
    assert_eq!(std::fs::read(h.paths.config_file()).unwrap(), before);
    assert!(!h.paths.profile_home_dir("agy", "work").exists());
    assert!(h.runs().is_empty());
}

#[test]
fn agy_fix_warns_when_sign_in_left_no_token_in_the_profile() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");

    let output = h.rtr(&["fix", "agy", "work"]);

    assert!(output.status.success(), "{output:?}");
    let stderr = text(&output.stderr);
    assert!(stderr.contains("left no sign-in at"), "{stderr}");
    assert!(stderr.contains("antigravity-oauth-token"), "{stderr}");
    assert_eq!(h.runs().len(), 1);
}

#[test]
fn agy_add_warns_only_when_sign_in_left_no_token_in_the_profile() {
    const WARNING: &str = "left no sign-in at";

    let h = AgyHarness::new();
    let silent = h.stub("agy", true, "");
    h.configure(&silent, &[], "");
    let output = h.rtr(&["add", "agy", "work"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = text(&output.stderr);
    assert!(stderr.contains(WARNING), "{stderr}");
    assert!(stderr.contains("antigravity-oauth-token"), "{stderr}");

    // This stub resolves the relative value through the filesystem, which
    // needs `$HOME/.gemini` to exist; AGY itself cleans the path lexically.
    let h = AgyHarness::new();
    std::fs::create_dir(h.home.join(".gemini")).unwrap();
    let signing_in = h.stub(
        "agy",
        true,
        "case \"$1\" in --app_data_dir=*) : > \"$HOME/.gemini/${1#--app_data_dir=}/antigravity-oauth-token\";; esac",
    );
    h.configure(&signing_in, &[], "");
    let output = h.rtr(&["add", "agy", "work"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = text(&output.stderr);
    assert!(!stderr.contains(WARNING), "{stderr}");
    assert!(h
        .paths
        .profile_home_dir("agy", "work")
        .join("antigravity-oauth-token")
        .is_file());
}

#[test]
fn agy_rm_deletes_only_the_rtr_home_and_paths_reports_the_flag() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(
        &stub,
        &[],
        "[tools.agy.profiles.work]\n[tools.agy.profiles.other]\n",
    );
    let gemini = h.home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&gemini).unwrap();
    std::fs::write(gemini.join("settings.json"), "{}").unwrap();
    for profile in ["work", "other"] {
        let home = h.paths.ensure_profile_home_dir("agy", profile).unwrap();
        std::fs::write(home.join("antigravity-oauth-token"), profile).unwrap();
    }

    let output = h.rtr(&["paths", "-j"]);
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let work = json["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["tool"] == "agy" && record["profile"] == "work")
        .unwrap_or_else(|| panic!("no agy/work record: {json}"));
    assert_eq!(work["home_env"], "");
    assert_eq!(work["home_flag"], "--app_data_dir");
    assert_eq!(
        work["home"],
        h.paths
            .profile_home_dir("agy", "work")
            .display()
            .to_string()
    );

    let output = h.rtr(&["rm", "agy", "work", "--yes"]);
    assert!(output.status.success(), "{output:?}");
    assert!(!h.paths.profile_home_dir("agy", "work").exists());
    assert!(h
        .paths
        .profile_home_dir("agy", "other")
        .join("antigravity-oauth-token")
        .is_file());
    assert_eq!(
        std::fs::read_to_string(gemini.join("settings.json")).unwrap(),
        "{}"
    );
    assert!(h.runs().is_empty());
}

#[test]
fn agy_profile_may_follow_native_flags_and_print_follows_the_delimiter() {
    let h = AgyHarness::new();
    let stub = h.stub("agy", true, "");
    h.configure(&stub, &[], "[tools.agy.profiles.work]\n");

    let output = h.rtr(&["agy", "--model", "m", "-p", "work"]);
    assert!(output.status.success(), "{output:?}");
    let output = h.rtr(&["agy", "-p", "work", "--", "-p", "prompt"]);
    assert!(output.status.success(), "{output:?}");

    let runs = h.runs();
    assert_eq!(runs.len(), 2, "{runs:?}");
    let home = h.real_home("work");
    assert_eq!(h.resolve_app_data_dir(&runs[0].args[0]), home);
    assert_eq!(runs[0].args[1..], ["--model", "m"]);
    assert_eq!(h.resolve_app_data_dir(&runs[1].args[0]), home);
    assert_eq!(runs[1].args[1..], ["-p", "prompt"]);
}

#[test]
fn agy_symlinked_command_runs_the_hashed_target_not_the_link() {
    let h = AgyHarness::new();
    let script_path = h.root.join("script-path.txt");
    // The kernel hands a `#!` script the path it executed as `$0`.
    let stub = h.stub(
        "agy",
        true,
        &format!("printf '%s' \"$0\" > '{}'", script_path.display()),
    );
    let link = h.root.join("agy-link");
    std::os::unix::fs::symlink(&stub, &link).unwrap();
    h.configure(&link, &[], "[tools.agy.profiles.work]\n");

    let output = h.rtr(&["agy", "-p", "work"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(h.runs().len(), 1);
    assert_eq!(
        std::fs::read_to_string(&script_path).unwrap(),
        stub.canonicalize().unwrap().display().to_string()
    );
}
