"""Disposable GitHub emulator. No private model or user books."""
from pathlib import Path
import sys
import time
from happy_path import Walk, Device, MODELS

out=Path('/tmp/walk')
out.mkdir(exist_ok=True)
apk=Path('/tmp/test.apk')
d=Device('emulator-5554',out)
w=Walk(d,False,apk)

def enter():
    d.press('^More$', 'Immersive audiobook')
    d.press('Immersive audiobook', 'Apply direction')

def score():
    d.shell(f'mkdir -p /sdcard/Documents/{MODELS}')
    d.shell('wm size 1600x2200; wm density 280')
    d.fresh(apk)
    d.wait('^More$')
    enter()
    w.screen('review')
    assert d.wait('Ask director')['enabled']
    d.tap(d.wait('Ask director'))
    d.wait('Draft only|d1 .*ms',240)
    w.screen('scored')
    print('PASS native public 600M inference')
    d.tap(d.wait('Apply direction'))
    d.wait('1 reviewed|Saved.*throughout')
    print('PASS reviewed a line')
    d.shell('input keyevent BACK')
    d.wait('^More$')

def setup():
    w.get_model()
    enter()
    d.wait('3 reviewed')
    print('PASS loaded cast')
    w.screen('ready')
    assert d.wait('Render chapter')['enabled']

def render():
    d.adb('root')
    d.adb('wait-for-device')
    d.shell('svc power stayon true')
    d.tap(d.wait('Render chapter'))
    end=time.monotonic()+5400
    while True:
        time.sleep(20)
        path=d.shell('find /data/user/0/dev.ggtts.ggtts_app/files/reads -name audio.flac |head -1',check=False)
        if path.endswith('/audio.flac'):
            print('bytes staged',d.shell('stat -c %s '+path,check=False))
            if '.tmp/' not in path:
                break
        if time.monotonic()>end:
            raise TimeoutError('chapter')
    print('PASS chapter published')
    print('\n'.join(line for line in d.shell('logcat -d -s flutter').splitlines() if 'WUXIA' in line))
    d.adb('pull',path,'/tmp/verified.flac')
    audio=Path('/tmp/verified.flac').read_bytes()
    assert audio[:4]==b'fLaC'
    info=int.from_bytes(audio[18:26],'big')
    samples=info&((1<<36)-1)
    rate=info>>44
    assert samples>0 and rate>0
    print('PASS FLAC',len(audio),'bytes',samples,'samples',rate,'Hz',samples/rate,'seconds')

{'score':score,'setup':setup,'render':render}[sys.argv[1]]()
