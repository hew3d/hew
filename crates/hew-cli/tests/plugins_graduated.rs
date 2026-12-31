//! `hew-cli plugin` is in every build (GRADUATION-PLAN D43). Run in both
//! configurations; the production one is the point.

fn cli(args: &[&str]) -> (bool, String) {
    let out = std::process::Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    )
    .args(args)
    .output()
    .expect("hew-cli runs");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn the_usage_names_the_plugin_subcommand_and_it_answers_help() {
    let (ok, usage) = cli(&["--help"]);
    assert!(ok, "{usage}");
    assert!(
        usage
            .lines()
            .any(|l| l.split_whitespace().any(|w| w == "plugin")),
        "{usage}"
    );
    let (helped, help) = cli(&["plugin", "--help"]);
    assert!(helped, "{help}");
    assert!(help.contains("dev") && help.contains("list"), "{help}");
    assert!(!help.contains("Plugins switch"), "{help}");
}
