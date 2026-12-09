"""device_flows.py's dart-defines stay short enough for a Windows command line (#982).

Flutter hands every dart-define to Gradle on its command line. The flow texts (with the size ladder) once went there
as one base64 define, and Gradle failed on Windows with "The command line is too long". They now travel as a file.
"""

import importlib.util
import json
import pathlib
import unittest

MODULE = pathlib.Path(__file__).with_name("device_flows.py")
spec = importlib.util.spec_from_file_location("device_flows", MODULE)
flows = importlib.util.module_from_spec(spec)
spec.loader.exec_module(flows)


class DefinesTest(unittest.TestCase):
    def test_every_flow_runs_with_short_defines(self):
        defines = flows.flow_defines("20261209T000000Z", list(flows.FLOWS))
        self.assertEqual(defines["FLOW_TEXTS_FILE"], flows.TEXTS_FILE)
        self.assertNotIn("FLOW_TEXTS", defines)
        self.assertLessEqual(sum(len(k) + len(v) for k, v in defines.items()), flows.DEFINES_LIMIT)

    def test_the_texts_would_not_fit_as_a_define(self):
        # The control: what the texts cost as a define, which is why they travel as a file.
        size = len(json.dumps(flows.texts(), ensure_ascii=False).encode())
        self.assertGreater(size * 4 // 3, flows.DEFINES_LIMIT)
        self.assertIn("ladder", flows.texts())

    def test_a_define_over_the_limit_refuses(self):
        with self.assertRaises(SystemExit):
            flows.flow_defines("x" * (flows.DEFINES_LIMIT + 1), ["short-line"])


if __name__ == "__main__":
    unittest.main()
