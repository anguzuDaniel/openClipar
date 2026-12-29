use anyhow::Result;

#[test]
fn version_uses_public_command_name() -> Result<()> {
    for flag in ["--version", "-V"] {
        let output = assert_cmd::Command::new(codex_utils_cargo_bin::cargo_bin("codex")?)
            .arg(flag)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let output = String::from_utf8(output)?;
        insta::assert_snapshot!(
            output.replace(env!("CARGO_PKG_VERSION"), "[VERSION]"),
            @"openclipar [VERSION]"
        );
    }
    Ok(())
}

#[test]
fn help_uses_public_command_name() -> Result<()> {
    let output = assert_cmd::Command::new(codex_utils_cargo_bin::cargo_bin("codex")?)
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output)?;
    let header = output.split("Commands:").next().unwrap().trim();
    insta::assert_snapshot!(header, @r"
    openClipar CLI

    If no subcommand is specified, options will be forwarded to the interactive CLI.

    Usage: openclipar [OPTIONS] [PROMPT]
           openclipar [OPTIONS] <COMMAND> [ARGS]
    ");
    Ok(())
}
