"""Exercise the real launcher without building the GPU backend."""
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]


def armed_path(directory, stand_ins):
    """A PATH with only `stand_ins` (name to script) and the system tools of
    lib/stand-ins.sh, or a failure if a stand-in cannot run from `directory`."""
    bin_dir = Path(directory) / "bin"
    script = f". {shlex.quote(str(ROOT / 'scripts/tests/lib/stand-ins.sh'))}\n"
    for name, body in stand_ins.items():
        script += (f"printf %s {shlex.quote(body)} | "
                   f"plant_stand_in {shlex.quote(str(bin_dir))} {name}\n")
    script += f"arm_stand_ins {shlex.quote(str(bin_dir))} {' '.join(stand_ins)}\n"
    script += 'printf %s "$STAND_IN_PATH"'
    result = subprocess.run(["bash", "-c", script], capture_output=True, text=True)
    if result.returncode:
        raise AssertionError(result.stderr)
    return result.stdout


class DevelopmentLauncher(unittest.TestCase):
    def test_conflict_cleanup_preserves_recovery_containers(self):
        script = '''
export LAUNCH_SH_NO_MAIN=1
source "$1"
docker() {
    if [[ "$*" == 'ps -a --format {{.Names}}' ]]; then
        printf '%s\\n' visionclaw_container visionclaw-recovery-fixture
    else
        printf '%s\\n' "$*" >> "$CALLS"
    fi
}
cleanup_conflicts
'''
        with tempfile.TemporaryDirectory() as directory:
            calls = Path(directory) / "calls"
            result = subprocess.run(
                ["bash", "-c", script, "fixture", str(ROOT / "scripts/launch.sh")],
                env=dict(os.environ, CALLS=str(calls),
                         PATH=armed_path(directory, {"docker": "#!/bin/sh\nexit 98\n"})),
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(calls.read_text().splitlines(), ["rm -f visionclaw_container"])

    def test_build_restart_and_failed_build(self):
        with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryDirectory() as checkout:
            root = Path(directory)
            host = Path(checkout)
            # The wrapper refuses to build without a verified .dev-inputs stamp
            # (ADR-2008, 2026-10-07); publish one the way launch.sh does, from
            # a checkout outside APP_ROOT (in the container it is the pruned
            # /app/.dev-inputs, never a walked build-input tree).
            (host / "Cargo.toml").write_text("[package]\nname = \"fixture\"\n")
            subprocess.run(["bash", str(ROOT / "scripts/lib/dev-inputs.sh"), "--publish",
                            str(host)], check=True, capture_output=True)
            # Already in sync and old, so the copy does not itself look like a
            # fresh build input on the second start.
            (root / "Cargo.toml").write_text("[package]\nname = \"fixture\"\n")
            os.utime(root / "Cargo.toml", (1, 1))
            (root / "src").mkdir()
            (root / "src/main.rs").write_text("fn main() {}")
            os.utime(root / "src/main.rs", (1, 1))
            (root / "errors.log").write_text("previous fatal diagnostic\n")
            path = armed_path(root, {
                "nvidia-smi": "#!/bin/sh\necho 8.9\n",
                "cargo": '''#!/bin/bash
echo "$*" >> "$APP_ROOT/cargo.calls"
[[ "$*" == "clean" ]] && exit 0
[[ "${FAIL_BUILD:-0}" == 1 ]] && exit 1
[[ "$*" == "build --locked --profile dev-runtime --features gpu,ontology,dev-auth" ]] || exit 5
[[ "$CARGO_PROFILE_DEV_RUNTIME_DEBUG_ASSERTIONS" == true ]] || exit 6
mkdir -p "$APP_ROOT/target/dev-runtime"
printf '#!/bin/sh\\necho backend-started\\n' > "$APP_ROOT/target/dev-runtime/visionclaw-server"
chmod +x "$APP_ROOT/target/dev-runtime/visionclaw-server"
''',
            })
            env = dict(os.environ, APP_ROOT=str(root), DEV_INPUTS_DIR=str(host / ".dev-inputs"),
                       PATH=path,
                       RUST_ERROR_LOG=str(root / "errors.log"),
                       SKIP_RUST_REBUILD="false", BUILD_FEATURES="gpu,ontology,dev-auth")
            for key in ("RUST_BINARY", "BUILD_STAMP", "FAIL_BUILD"):
                env.pop(key, None)
            def run():
                return subprocess.run(["bash", str(ROOT / "scripts/rust-backend-wrapper.sh")],
                                      env=env, capture_output=True, text=True)
            first = run()
            self.assertEqual(first.returncode, 0, first.stdout + first.stderr)
            self.assertIn("backend-started", first.stdout)
            second = run()
            self.assertEqual(second.returncode, 0, second.stdout + second.stderr)
            self.assertIn("Skipping cargo", second.stdout)
            self.assertEqual(len((root / "cargo.calls").read_text().splitlines()), 1)
            self.assertEqual((root / "errors.log").read_text(), "previous fatal diagnostic\n")
            # Skipping the build runs the binary that the last build made.
            skipped = subprocess.run(["bash", str(ROOT / "scripts/rust-backend-wrapper.sh")],
                                     env=dict(env, SKIP_RUST_REBUILD="true"),
                                     capture_output=True, text=True)
            self.assertEqual(skipped.returncode, 0, skipped.stdout + skipped.stderr)
            self.assertIn("backend-started", skipped.stdout)
            self.assertEqual(len((root / "cargo.calls").read_text().splitlines()), 1)
            (root / "target/.visionclaw-dev-runtime-build-stamp").write_text("old release identity")
            env["FAIL_BUILD"] = "1"
            failed = run()
            self.assertNotEqual(failed.returncode, 0)
            self.assertNotIn("backend-started", failed.stdout)

    def test_development_identity_and_shared_entrypoint(self):
        manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
        profile = manifest["profile"]["dev-runtime"]
        self.assertEqual(profile["inherits"], "release")
        self.assertIs(profile["debug-assertions"], True)
        entrypoint = (ROOT / "scripts/dev-entrypoint.sh").read_text()
        self.assertIn("/app/scripts/rust-backend-wrapper.sh >>", entrypoint)
        self.assertNotIn("cargo build --release", entrypoint)


if __name__ == "__main__":
    unittest.main()
