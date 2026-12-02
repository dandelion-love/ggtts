import os
from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parent.parent


@unittest.skipIf(os.name == 'nt', 'requires bash')
class ProbeModeTest(unittest.TestCase):
    def test_conflicting_or_unknown_modes_refuse_before_build(self):
        base = dict(os.environ, GGTTS_TINY_TALKER='unused', GGTTS_CODEC='unused',
                    CARGO_TARGET_DIR='unused', GGTTS_PROBE_REVISION='unused')
        for mode, portable in [('native', ''), ('portable', ''), ('unknown', '1')]:
            env = dict(base, GGTTS_PROBE_BUILD_MODE=mode, GGML_PORTABLE=portable)
            result = subprocess.run(['bash', 'scripts/run_held_prefix_probe.sh'], cwd=ROOT,
                                    env=env, capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertNotIn('Compiling', result.stdout + result.stderr)


if __name__ == '__main__':
    unittest.main()
