"""Disposable GitHub emulator. No private model or user books."""
from pathlib import Path
from happy_path import Walk, Device, MODELS

out=Path('/tmp/walk')
out.mkdir(exist_ok=True)
apk=Path('/tmp/test.apk')
d=Device('emulator-5554',out)
d.shell(f'mkdir -p /sdcard/Documents/{MODELS}')
d.shell('wm size 1600x2200; wm density 280')
d.fresh(apk)
w=Walk(d,False,apk)
w.first_launch()

def review():
    d.press('^More$', 'Immersive audiobook')
    d.press('Immersive audiobook', 'Apply direction')
    w.screen('review')
    d.tap(d.wait('Apply direction'))
    d.wait('1 reviewed|Saved.*throughout')
    print('PASS reviewed a line')

review()
d.shell('input keyevent BACK')
d.wait('^More$')
w.get_model()
d.press('^More$', 'Immersive audiobook')
d.press('Immersive audiobook','Apply direction')
d.wait('1 reviewed')
print('PASS persisted decision')
w.screen('ready')
assert d.wait('Render chapter')['enabled']
d.tap(d.wait('Render chapter'))
d.wait('Chapter saved',1200)
w.screen('rendered')
print('PASS chapter published')
