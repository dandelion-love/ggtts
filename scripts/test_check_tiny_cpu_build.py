import tempfile
import unittest
from pathlib import Path
from check_tiny_cpu_build import inspect, KEYS

class BuildEvidenceTest(unittest.TestCase):
    def test_requires_complete_unique_files_and_expected_mode(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); base=root/'release/build/ggtts-ggml-sys-one/out/build'; base.mkdir(parents=True)
            with self.assertRaises(ValueError): inspect(root, 'native')
            cache=base/'CMakeCache.txt'; cache.write_text(''.join(f'{k}:BOOL={"ON" if k == "GGML_NATIVE" else "OFF"}\n' for k in KEYS))
            with self.assertRaises(ValueError): inspect(root, 'native')
            flags=base/'src/CMakeFiles/ggml-cpu.dir/flags.make'; flags.parent.mkdir(parents=True); flags.write_text('C_FLAGS = -O3 -march=native\n')
            with self.assertRaises(ValueError): inspect(root, 'native')  # missing CXX flags
            flags.write_text('C_FLAGS = -O3 -march=native\nCXX_FLAGS = -O3\n')
            with self.assertRaises(ValueError): inspect(root, 'native')  # wrong CXX selection
            flags.write_text('C_FLAGS = -O3 -march=native\nCXX_FLAGS = -O3 -march=native\n')
            self.assertEqual(inspect(root, 'native')[0]['GGML_NATIVE'], 'ON')
            with self.assertRaises(ValueError): inspect(root, 'portable')
            cache.write_text(cache.read_text().replace('GGML_NATIVE:BOOL=ON', 'GGML_NATIVE:BOOL=OFF'))
            with self.assertRaises(ValueError): inspect(root, 'portable')  # native flags are forbidden
            flags.write_text('C_FLAGS = -O3 -mavx2\nCXX_FLAGS = -O3 -mavx2\n')
            self.assertEqual(inspect(root, 'portable')[0]['GGML_NATIVE'], 'OFF')
            flags.write_text('C_FLAGS = -O3 -mavx512f\nCXX_FLAGS = -O3 -mavx2\n')
            with self.assertRaises(ValueError): inspect(root, 'portable')
            flags.write_text('C_FLAGS = -O3 -mavx2\nCXX_FLAGS = -O3 -march=skylake-avx512\n')
            with self.assertRaises(ValueError): inspect(root, 'portable')
            cache.write_text(cache.read_text().replace('GGML_NATIVE:BOOL=OFF', 'GGML_NATIVE:BOOL=ON'))
            flags.write_text('C_FLAGS = -O3 -march=native\nCXX_FLAGS = -O3 -march=native\n')
            cache.write_text(cache.read_text().replace('GGML_AVX2:BOOL=OFF\n', ''))
            with self.assertRaises(ValueError): inspect(root, 'native')

if __name__ == '__main__': unittest.main()
