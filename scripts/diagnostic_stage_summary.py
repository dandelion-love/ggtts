"""Summarize private captures after independent tapped-versus-untapped PCM validation.

This checks repeats only within the requested interval. It does not itself prove
that tracing preserved final PCM or that instrumented intermediates are unchanged.
"""
import argparse
import json
from pathlib import Path

from diagnostic_stage_compare import compare_captures

LIMIT = 128 * 1024 * 1024


def read_file(directory, name, limit=LIMIT):
    if not isinstance(name, str) or not name or Path(name).name != name:
        raise ValueError('invalid capture filename')
    path = directory / name
    if path.is_symlink() or not path.is_file() or path.resolve().parent != directory:
        raise ValueError('capture file escapes directory')
    if path.stat().st_size > limit:
        raise ValueError('capture file exceeds limit')
    with path.open('rb') as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError('capture file exceeds limit')
    return data


def load_manifest(directory, frames):
    manifest = json.loads(read_file(directory, f'{frames}.json', 1024 * 1024))
    if not isinstance(manifest, list) or not 1 <= len(manifest) <= 32:
        raise ValueError('invalid stage manifest')
    if any(not isinstance(row, dict) or row.get('input_frames') != frames for row in manifest):
        raise ValueError('wrong graph length')
    labels = [row.get('label') for row in manifest]
    if any(not isinstance(label, str) or not label for label in labels) or len(set(labels)) != len(labels):
        raise ValueError('missing or duplicate stage label')
    return manifest


def summarize(directory, start, end, expected):
    directory = Path(directory).resolve(strict=True)
    a, b = load_manifest(directory, 48), load_manifest(directory, 64)
    if [x['label'] for x in a] != [x['label'] for x in b]:
        raise ValueError('stage order differs')
    if not expected or [x['label'] for x in a] != expected:
        raise ValueError('unexpected or missing stages')
    result = []
    for x, y in zip(a, b):
        captures = []
        for record in (x, y):
            if record.get('file') == record.get('repeat_file'):
                raise ValueError('repeat capture must be a distinct file')
            item = dict(record)
            item['data'] = read_file(directory, item.pop('file'))
            repeat = dict(item, data=read_file(directory, item.pop('repeat_file')))
            if compare_captures(item, repeat, start_frame=start, end_frame=end)[0] != 0:
                raise ValueError(f"unrepeatable stage: {item['label']}")
            captures.append(item)
        count, first, first_time, maximum, _ = compare_captures(*captures, start_frame=start, end_frame=end)
        result.append({'label': x['label'], 'mismatches': count, 'first_coordinate': first,
                       'first_stage_time': first_time, 'max_abs': maximum,
                       'units_per_frame': x['units_per_frame']})
    return result


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('directory')
    parser.add_argument('--start', type=int, required=True)
    parser.add_argument('--end', type=int, required=True)
    parser.add_argument('--expected', required=True, help='comma-separated expected ordered stage labels')
    args = parser.parse_args()
    print(json.dumps(summarize(args.directory, args.start, args.end, args.expected.split(',')), indent=2))
