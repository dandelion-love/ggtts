#!/usr/bin/env python3
"""cp_requant.py's scopes requantize exactly the tensors they name, copy the rest byte for byte, and refuse what they
cannot do. Runs on a tiny synthetic talker GGUF; needs numpy and gguf-py, no model and no libggml.

    python3 crates/ggtts-qwen3-tts/scripts/test_cp_requant.py
"""
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np

import gguf

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cp_requant  # noqa: E402

Q8, Q4, F32 = gguf.GGMLQuantizationType.Q8_0, gguf.GGMLQuantizationType.Q4_0, gguf.GGMLQuantizationType.F32

# name -> (rows, cols, type), shaped like the released talker's tensors at a toy size.
TENSORS = {
    'talker.text_embd.weight': (64, 64, Q8),
    'talker.codec_embd.weight': (64, 64, Q8),
    'talker.codec_head.weight': (64, 64, Q8),
    'talker.blk.0.attn_q.weight': (64, 64, Q8),
    'talker.blk.0.ffn_down.weight': (32, 64, Q8),
    'talker.blk.0.attn_norm.weight': (1, 64, F32),
    'code_pred.codec_embd.0.weight': (64, 64, Q8),
    'code_pred.lm_head.0.weight': (64, 64, Q8),
    'code_pred.mtp_proj.weight': (32, 64, Q8),
    'code_pred.blk.0.ffn_up.weight': (64, 32 * 2, Q8),
    'code_pred.blk.0.ffn_norm.weight': (1, 64, F32),
}
BLOCK_LINEARS = {'talker.blk.0.attn_q.weight', 'talker.blk.0.ffn_down.weight', 'code_pred.blk.0.ffn_up.weight'}
CODE_PREDICTOR = {'code_pred.lm_head.0.weight', 'code_pred.mtp_proj.weight', 'code_pred.blk.0.ffn_up.weight'}


def write_fixture(path):
    rng = np.random.default_rng(602)
    w = gguf.GGUFWriter(str(path), arch='qwen3-tts')
    w.add_uint32('qwen3-tts.block_count', 1)
    w.add_string('general.name', 'toy talker')
    floats = {}
    for name, (rows, cols, ty) in TENSORS.items():
        f = rng.standard_normal((rows, cols)).astype(np.float32) * 0.05
        if ty == F32:
            f = f.reshape(cols)
            w.add_tensor(name, f)
        else:
            w.add_tensor(name, gguf.quants.quantize(f, ty), raw_dtype=ty)
        floats[name] = f
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()
    return floats


def tensors(path):
    r = gguf.GGUFReader(str(path))
    return r, {t.name: t for t in r.tensors}


class Scopes(unittest.TestCase):
    def setUp(self):
        # GGUFReader memory-maps its file, which Windows will not delete while mapped.
        self.dir = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.src = Path(self.dir.name) / 'talker-q8_0.gguf'
        self.floats = write_fixture(self.src)
        _, self.before = tensors(self.src)

    def tearDown(self):
        self.dir.cleanup()

    def run_requant(self, *args):
        dst = Path(self.dir.name) / 'out.gguf'
        changed = cp_requant.main([str(self.src), str(dst), *args])
        reader, after = tensors(dst)
        return changed, reader, after

    def assert_only(self, after, changed_names, ty):
        self.assertEqual(sorted(after), sorted(self.before))
        for name, t in after.items():
            if name in changed_names:
                self.assertEqual(t.tensor_type, ty, name)
                # Within Q4_0's error of the original floats: each block of 32 keeps its scale.
                err = np.abs(gguf.quants.dequantize(t.data, t.tensor_type) - self.floats[name]).max()
                self.assertLess(err, 0.05, name)
            else:
                self.assertEqual(t.tensor_type, self.before[name].tensor_type, name)
                self.assertEqual(bytes(t.data), bytes(self.before[name].data), name)

    def test_blocks_requantizes_block_linears_only(self):
        changed, reader, after = self.run_requant('--type', 'q4_0', '--scope', 'blocks')
        self.assertEqual(changed, len(BLOCK_LINEARS))
        self.assert_only(after, BLOCK_LINEARS, Q4)
        # Heads and embeddings stay q8_0.
        for name in ('talker.codec_head.weight', 'code_pred.lm_head.0.weight', 'talker.text_embd.weight',
                     'talker.codec_embd.weight', 'code_pred.codec_embd.0.weight'):
            self.assertEqual(after[name].tensor_type, Q8, name)
        self.assertEqual(reader.fields['qwen3-tts.block_count'].contents(), 1)
        self.assertEqual(reader.fields['general.name'].contents(), 'toy talker')

    def test_no_options_make_the_default_q4_0_blocks(self):
        changed, _, after = self.run_requant()
        self.assertEqual(changed, len(BLOCK_LINEARS))
        self.assert_only(after, BLOCK_LINEARS, Q4)

    def test_code_predictor_scope_is_the_old_behaviour(self):
        changed, _, after = self.run_requant('--type', 'q4_0', '--scope', 'code-predictor')
        self.assertEqual(changed, len(CODE_PREDICTOR))
        self.assert_only(after, CODE_PREDICTOR, Q4)

    def test_q8_0_stays_selectable_and_is_a_no_op(self):
        changed, _, after = self.run_requant('--type', 'q8_0')
        self.assertEqual(changed, 0)
        self.assert_only(after, set(), Q8)

    def test_k_type_without_libggml_is_refused(self):
        dst = Path(self.dir.name) / 'refused.gguf'
        with self.assertRaises(SystemExit) as e:
            cp_requant.main([str(self.src), str(dst), '--type', 'q4_K', '--scope', 'blocks'])
        self.assertNotEqual(e.exception.code, 0)
        self.assertFalse(dst.exists())

    def test_unknown_scope_is_refused(self):
        with self.assertRaises(SystemExit) as e:
            cp_requant.main([str(self.src), str(Path(self.dir.name) / 'x.gguf'), '--type', 'q4_0', '--scope', 'all'])
        self.assertNotEqual(e.exception.code, 0)


if __name__ == '__main__':
    unittest.main()
