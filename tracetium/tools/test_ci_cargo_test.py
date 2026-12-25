#!/usr/bin/env python3
"""Self-test of ci_cargo_test.sh with the real cargo: which runs may turn green by the retry of a failed test.

A small workspace in a temporary folder has one crate per behaviour; every case turns some of them on. An ordinary
test that fails once and passes alone is retried. A test program that crashed, or a failed doctest, has no name the
retry could run, so nothing may hide it (it was hidden when an ordinary test failed in the same run).

usage: test_ci_cargo_test.py   (needs cargo and bash; run in the CI job `lint`)
"""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ON = 'fn on(what: &str) -> bool {\n    std::env::var("CASE").unwrap().split(\',\').any(|c| c == what)\n}\n'
CRATES = {
    # fails in the first run only: a file remembers it
    "flaky": "#[cfg(test)]\n" + ON + '''
#[test]
fn fails_once() {
    let seen = std::path::PathBuf::from(std::env::var("SEEN").unwrap());
    if on("flaky") && !seen.exists() {
        std::fs::write(&seen, "").unwrap();
        panic!("the first run");
    }
}
#[test]
fn passes() {}
''',
    "broken": "#[cfg(test)]\n" + ON + '#[test]\nfn always_fails() {\n    assert!(!on("broken"));\n}\n',
    "crash": "#[cfg(test)]\n" + ON + '#[test]\nfn aborts() {\n    if on("crash") {\n        std::process::abort();\n    }\n}\n',
    "docs": '/// ```\n/// assert!(!std::env::var("CASE").unwrap().split(\',\').any(|c| c == "doctest"));\n/// ```\npub fn documented() {}\n',
}
# (tests that fail, does the script pass, is there a retry)
CASES = [
    ("", True, False),
    ("flaky", True, True),
    ("broken", False, True),
    ("flaky,broken", False, True),
    ("crash", False, False),
    ("doctest", False, False),
    ("flaky,crash", False, False),
    ("flaky,doctest", False, False),
    ("flaky,crash,doctest", False, False),
]


def main() -> int:
    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "w"
        for name, src in CRATES.items():
            (root / name / "src").mkdir(parents=True)
            (root / name / "Cargo.toml").write_text(f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2021"\n')
            (root / name / "src" / "lib.rs").write_text(src)
        members = ", ".join(f'"{n}"' for n in CRATES)
        (root / "Cargo.toml").write_text(f'[workspace]\nresolver = "2"\nmembers = [{members}]\n')
        toolchain = (TOOLS.parent.parent / "rust-toolchain.toml").read_text()
        (root / "rust-toolchain.toml").write_text(toolchain)
        for i, (case, passes, retries) in enumerate(CASES):
            run = Path(tmp) / f"run{i}"
            run.mkdir()
            env = {**os.environ, "CASE": case, "SEEN": str(run / "seen"), "RUNNER_TEMP": str(run),
                   "CARGO_TARGET_DIR": str(Path(tmp) / "target"), "CARGO_TERM_COLOR": "never"}
            p = subprocess.run(["bash", str(TOOLS / "ci_cargo_test.sh")], cwd=root, env=env, capture_output=True,
                               text=True)
            retried = "::warning title=test retried alone::" in p.stdout
            ok = (p.returncode == 0, retried) == (passes, retries)
            bad += not ok
            print(f"{'ok  ' if ok else 'FAIL'} fails: {case or 'nothing'} -> exit {p.returncode}, retried: {retried}")
            if not ok:
                print(p.stdout[-3000:] + p.stderr[-3000:])
    print(f"ci_cargo_test.sh self-test: {bad} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
