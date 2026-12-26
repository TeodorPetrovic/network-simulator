use std::process::Command;

pub(crate) const MALFORMED_ALLOWLIST_CHILD_ENV: &str =
    "NETWORK_SIMULATOR_MALFORMED_ALLOWLIST_CHILD";
pub(crate) const MALFORMED_ALLOWLIST_CHILD_VALUE: &str =
    "network-simulator-malformed-allowlist-child-v1";
pub(crate) const VPCS_FIXTURE_ENV: &str = "NETWORK_SIMULATOR_TEST_VPCS_FIXTURE";
pub(crate) const VPCS_FIXTURE_VALUE: &str = "network-simulator-vpcs-console-fixture-v1";
pub(crate) const VPCS_FIXTURE_PORT_ENV: &str = "NETWORK_SIMULATOR_TEST_VPCS_CONSOLE_PORT";
pub(crate) const VPCS_FIXTURE_READY_ENV: &str = "NETWORK_SIMULATOR_TEST_VPCS_READY_FILE";

// Child probes that still spawn themselves: malformed-allowlist and the VPCS
// console fixture. The HTTP policy test runs in-process against injected
// host-validation inputs instead of using an isolated child marker.
pub(crate) const CHILD_MARKER_ENV_VARS: [&str; 2] =
    [MALFORMED_ALLOWLIST_CHILD_ENV, VPCS_FIXTURE_ENV];

pub(crate) fn has_explicit_child_marker(env_var: &str, expected_value: &str) -> bool {
    std::env::var(env_var).ok().as_deref() == Some(expected_value)
}

pub(crate) fn clear_child_markers(command: &mut Command) {
    for marker in CHILD_MARKER_ENV_VARS {
        command.env_remove(marker);
    }
}

pub(crate) fn assert_exactly_one_libtest_passed(stdout: &str, stderr: &str, context: &str) {
    let result_lines: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("test result:"))
        .collect();
    assert_eq!(
        result_lines.len(),
        1,
        "{context} did not emit exactly one libtest result line:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let line = result_lines[0]
        .strip_prefix("test result: ")
        .expect("libtest result line has its standard prefix");
    let (outcome, counts) = line
        .split_once(". ")
        .expect("libtest result line has an outcome and counts");
    assert_eq!(
        outcome, "ok",
        "{context} libtest result was not ok:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let counts: Vec<&str> = counts.split(';').map(str::trim).collect();
    assert!(
        counts.len() >= 3,
        "{context} libtest result line lacked counts: {line:?}"
    );
    assert_eq!(
        counts[0], "1 passed",
        "{context} did not run exactly one test: {line:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        counts[1], "0 failed",
        "{context} child test failed: {line:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        counts[2], "0 ignored",
        "{context} child test was ignored: {line:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
