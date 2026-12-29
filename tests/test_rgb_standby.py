"""rgb-standby.sh with stub LED scripts, a stub OpenRGB and a private runtime directory."""

from pathlib import Path
import os
import subprocess
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"


class Sandbox(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dir = Path(temp.name)
        self.mark = self.dir / "rgb-naranja.standby"
        self.state = self.dir / "rgb-naranja.state"
        self.calls = self.dir / "calls"
        for name in ("rgb-off.sh", "apply-naranja.sh"):
            self.stub(name)
        self.stub("openrgb")
        self.stub("journalctl", output="INFO Profile Dev selected; applying #8000FF")

    def stub(self, name, status=0, output=""):
        path = self.dir / name
        path.write_text(f'#!/bin/sh\necho "{name} $*" >> "{self.calls}"\necho "{output}"\nexit {status}\n')
        path.chmod(0o755)

    def run_script(self, *args):
        env = {
            **os.environ,
            "XDG_RUNTIME_DIR": str(self.dir),
            "RGB_SCRIPTS": str(self.dir),
            "OPENRGB": str(self.dir / "openrgb"),
            "PATH": f"{self.dir}:{os.environ['PATH']}",
        }
        self.calls.write_text("")
        result = subprocess.run(
            [SCRIPTS / "rgb-standby.sh", *args], env=env, capture_output=True, text=True, timeout=20
        )
        return result, [c.split()[0] for c in self.calls.read_text().splitlines()]


class StandbyTest(Sandbox):
    def test_off_then_on_restores_lights_and_mouse_colour(self):
        result, calls = self.run_script("off")
        self.assertEqual((result.returncode, calls), (0, ["rgb-off.sh"]))
        self.assertIn("LEDs off", result.stdout)
        self.assertTrue(self.mark.exists())
        result, calls = self.run_script("on")
        self.assertEqual((result.returncode, calls), (0, ["apply-naranja.sh", "journalctl", "openrgb"]))
        self.assertIn("-c 8000FF", self.calls.read_text())
        self.assertIn("LEDs on", result.stdout)
        self.assertFalse(self.mark.exists())

    def test_on_without_a_standby_does_nothing(self):
        result, calls = self.run_script("on")
        self.assertEqual((result.returncode, calls, result.stdout), (0, [], ""))

    def test_lights_switched_off_by_hand_stay_off(self):
        self.state.write_text("off\n")
        result, calls = self.run_script("off")
        self.assertEqual((result.returncode, calls), (0, []))
        self.assertFalse(self.mark.exists())
        self.mark.touch()  # switched off by hand during the standby
        result, calls = self.run_script("on")
        self.assertEqual((result.returncode, calls), (0, []))
        self.assertFalse(self.mark.exists())

    def test_failures_are_reported_and_can_be_repeated(self):
        self.stub("rgb-off.sh", status=1)
        result, _ = self.run_script("off")
        self.assertEqual((result.returncode, "LEDs off" in result.stdout), (1, False))
        self.stub("apply-naranja.sh", status=1)
        result, _ = self.run_script("on")
        self.assertEqual((result.returncode, "LEDs on" in result.stdout), (1, False))
        self.assertTrue(self.mark.exists())
        self.stub("apply-naranja.sh")
        result, _ = self.run_script("on")
        self.assertEqual(result.returncode, 0)
        self.assertFalse(self.mark.exists())

    def test_rejects_other_arguments(self):
        for args in ((), ("dim",)):
            result, calls = self.run_script(*args)
            self.assertEqual((result.returncode, calls), (2, []))
            self.assertIn("usage", result.stderr)


if __name__ == "__main__":
    unittest.main()
