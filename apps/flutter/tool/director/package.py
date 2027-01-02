"""Assemble an unsigned, private arm64 test variant from the pinned reader host."""
import hashlib
import sys
from pathlib import Path
from zipfile import ZipFile, ZIP_STORED

host, work, scorer, license_file, notice, llama = map(Path, sys.argv[1:])
assert hashlib.sha256(host.read_bytes()).hexdigest() == 'd63f362415cf00a969ca5874818fd3f7cc23dc2cec5caef46b36066289aff742'


def variant(data):
    # Preserve the class names of the release host. Replace complete binary
    # XML string-pool entries only, without relocating other entries.
    def replace(before, after):
        nonlocal data
        def entry(s):
            return (chr(len(s)) + s + '\0').encode('utf-16-le')
        assert len(before) == len(after) and data.count(entry(before)) == 1
        data = data.replace(entry(before), entry(after))

    for suffix in ('', '.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION', '.reads', '.androidx-startup'):
        replace('dev.ggtts.ggtts_app' + suffix, 'dev.ggtts.ggtts_imm' + suffix)
    replace('ggtts', 'Fold8')
    return data


abi = 'lib/arm64-v8a/'
assets = 'assets/flutter_assets/'
replace_files = {abi + 'libapp.so': work / 'libapp.so',
                 abi + 'libflutter.so': work / 'engine.so',
                 abi + 'libggtts_director.so': work / 'libggtts_director.so',
                 assets + 'fonts/MaterialIcons-Regular.otf': work / 'icons.otf',
                 assets + 'assets/immersive/LICENSE': license_file,
                 assets + 'assets/immersive/NOTICE': notice,
                 assets + 'assets/immersive/llama-LICENSE': llama / 'LICENSE'}

with ZipFile(host) as base, ZipFile(work / 'unsigned.apk', 'w') as apk:
    for info in base.infolist():
        name = info.filename
        if name in replace_files or name.startswith(('lib/x86_64/', 'lib/armeabi-v7a/', 'assets/icl/')):
            continue
        if name in ('META-INF/1.SF', 'META-INF/1.RSA', 'META-INF/MANIFEST.MF'):
            continue
        data = base.read(info)
        if name == 'AndroidManifest.xml':
            data = variant(data)
        apk.writestr(name, data, compress_type=info.compress_type)
    for name, path in replace_files.items():
        apk.write(path, name, ZIP_STORED)
    digest = hashlib.sha256()
    with scorer.open('rb') as f:
        for i in range(25):
            block = f.read(16 * 1024 * 1024)
            digest.update(block)
            apk.writestr(assets + f'assets/immersive/d1-{i}', block)
        assert not f.read(1)
    assert digest.hexdigest() == '27e187634f07fe636f8bb9795f266bc89f40919d4e615bb3bdf5e3def57d1618'
