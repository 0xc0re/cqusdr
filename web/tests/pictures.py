"""Takes the pictures in the README, of the made-up station behind ?demo and nothing else.

    tools/page-check.sh --only pictures --shots docs/pictures
"""
from browser import *

if not options.shots:
    sys.exit("say where the pictures go: --shots docs/pictures")
fresh("visitor")
page = Page("?demo", width=1280, height=800, store='{"theme":"plain"}', before=CARD)
until(lambda: page.count(".pan") == 2)
time.sleep(40)  # until the waterfall reaches the bottom
page.shot("station")
page.press("#cc")
for n in range(2):
    page.press(".pan .cl")
page.press("#vg")
until(lambda: page.js("!document.getElementById('playday')?.hidden"))
time.sleep(2)
page.press("#playday")
page.key(" ")
# An evening, when dusk crosses the sea.
x, y, wide = page.js("(() => { const b = document.getElementById('dayslide').getBoundingClientRect(); return [b.x, b.y + b.height / 2, b.width] })()")
page.click(x + wide * .3, y)
page.js("document.activeElement.blur(); import('/util.js').then((m) => m.hideToast())")
time.sleep(1.5)
page.shot("world")
page.clean("the pictures")
finish()
