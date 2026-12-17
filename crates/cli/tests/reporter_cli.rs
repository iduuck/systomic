use std::fs;
use std::process::Command;

use tempfile::TempDir;

fn systomic_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_systomic"))
}

#[test]
fn cli_respects_config_reporter_and_cli_override() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("systomic.json"),
        r#"{
          "extends": ["recommended"],
          "reporter": "plain"
        }"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("Button.tsx"),
        "export const Button = () => <button className=\"focus:ring-2\">Save</button>;\n",
    )
    .unwrap();

    // 1. Uses `reporter: "plain"` from systomic.json when no CLI flag is passed.
    let plain_out = systomic_bin()
        .current_dir(tmp.path())
        .args(["check", "Button.tsx"])
        .output()
        .unwrap();
    assert_eq!(plain_out.status.code(), Some(1));
    let stdout = String::from_utf8(plain_out.stdout).unwrap();
    assert!(stdout.contains("Button.tsx:1:"), "{stdout}");
    assert!(stdout.contains("Checked 1 file(s)"), "{stdout}");
    assert!(!stdout.contains("╭─["), "{stdout}");

    // 2. CLI `--reporter json` overrides `reporter: "plain"` in systomic.json.
    let json_out = systomic_bin()
        .current_dir(tmp.path())
        .args(["check", "Button.tsx", "--reporter", "json"])
        .output()
        .unwrap();
    assert_eq!(json_out.status.code(), Some(1));
    let json_stdout = String::from_utf8(json_out.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_stdout).unwrap();
    assert_eq!(parsed["files_checked"], 1);
    assert!(
        parsed["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "prefer-focus-visible")
    );

    // 3. CLI `--reporter pretty` overrides `reporter: "plain"` in systomic.json.
    let pretty_out = systomic_bin()
        .current_dir(tmp.path())
        .args(["check", "Button.tsx", "-r", "pretty"])
        .output()
        .unwrap();
    assert_eq!(pretty_out.status.code(), Some(1));
    let pretty_stdout = String::from_utf8(pretty_out.stdout).unwrap();
    assert!(pretty_stdout.contains("╭─[Button.tsx:1:"), "{pretty_stdout}");
    assert!(pretty_stdout.contains("╰────"), "{pretty_stdout}");
    assert!(pretty_stdout.contains("Found "), "{pretty_stdout}");
}
