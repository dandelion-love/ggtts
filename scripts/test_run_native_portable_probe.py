import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent

FAKE = r'''import os, sys
from pathlib import Path
from test_check_native_portable_probe import sample
arm = os.environ['GGTTS_PROBE_BUILD_MODE']
case = os.environ['FAKE_CASE']
if case == 'native-error' and arm == 'native':
    print('unexpected setup failure')
    sys.exit(101)
if arm == 'native':
    assert not os.environ.get('GGML_PORTABLE')
    log, codes = sample(case != 'native-match')
    Path(os.environ['GGTTS_PROBE_SAVE_CODES']).write_bytes(codes)
    status = 0 if case == 'native-match' else 101
else:
    assert os.environ['GGML_PORTABLE'] == '1'
    path = Path(os.environ['GGTTS_PROBE_INPUT_CODES'])
    assert path.read_bytes() == bytes(4096)
    if case == 'tamper':
        path.chmod(0o600)
        path.write_bytes(bytes([1]) + bytes(4095))
    log, _ = sample(case == 'portable-mismatch')
    status = 101 if case == 'portable-mismatch' else 0
print(log)
sys.exit(status)
'''


@unittest.skipIf(os.name == 'nt', 'requires bash and a disposable git repo')
class RunnerTest(unittest.TestCase):
    def run_case(self, case):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            scripts = root / 'scripts'
            scripts.mkdir()
            for name in ('run_native_portable_probe.sh', 'check_native_portable_probe.py',
                         'test_check_native_portable_probe.py'):
                shutil.copy2(SCRIPTS / name, scripts / name)
            (scripts / 'fake_probe.py').write_text(FAKE)
            (scripts / 'run_held_prefix_probe.sh').write_text('#!/usr/bin/env bash\nexec python3 scripts/fake_probe.py\n')
            env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_CONFIG_')}
            def git(*args):
                return subprocess.check_output(['git', *args], cwd=root, env=env, text=True).strip()
            git('init', '-q')
            git('add', 'scripts')
            git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'test')
            scratch = root / 'temp'
            scratch.mkdir()
            (scratch / 'sentinel').write_text('keep')
            env.update(RUNNER_TEMP=str(scratch), GGTTS_PROBE_REVISION=git('rev-parse', 'HEAD'),
                       GGTTS_TINY_TALKER='unused', GGTTS_CODEC='unused', FAKE_CASE=case)
            result = subprocess.run(['bash', 'scripts/run_native_portable_probe.sh'], cwd=root,
                                    env=env, capture_output=True, text=True, timeout=30)
            self.assertEqual((scratch / 'sentinel').read_text(), 'keep')
            self.assertEqual([p.name for p in scratch.iterdir()], ['sentinel'])
            return result

    def test_native_match_is_inconclusive_without_portable(self):
        result = self.run_case('native-match')
        self.assertEqual(result.returncode, 78, result.stderr)
        self.assertIn('INCONCLUSIVE', result.stdout)
        self.assertNotIn('arm=portable', result.stdout)

    def test_same_code_replay_and_refusal_cases(self):
        result = self.run_case('portable-match')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('native_result=mismatch', result.stdout)
        self.assertIn('portable_result=match', result.stdout)
        failed = self.run_case('native-error')
        self.assertNotEqual(failed.returncode, 0)
        self.assertNotIn('arm=portable', failed.stdout)
        for case in ('portable-mismatch', 'tamper'):
            result = self.run_case(case)
            self.assertNotEqual(result.returncode, 0, case)


if __name__ == '__main__':
    unittest.main()
