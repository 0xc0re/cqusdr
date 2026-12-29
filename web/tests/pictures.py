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
# In 3D, with a receiver at one side and two windows sharing the other.
page.press(".pan:nth-of-type(2) .cl") if page.count(".pan") > 1 else None
for button in ("actb", "savedb"):
    page.press(f"#{button}")
    time.sleep(0.5)
DOCK = """(name, side) => { const w = [...document.querySelectorAll('.pan')].find((e) => e.ariaLabel?.startsWith(name)); w.querySelector('.pn').click();
    [...document.querySelectorAll('.where button')].find((e) => e.textContent.trim() === side).click(); }"""
for name, side in (("Receiver", "Left"), ("Activity", "Right"), ("Bookmarks", "Right")):
    page.js(f"({DOCK})({name!r}, {side!r})")
    time.sleep(0.6)
page.press("#three")
until(lambda: page.js("document.documentElement.matches('.relief:not(.folding)')"), 40)
time.sleep(6)
page.shot("docked")
page.press("#three")
until(lambda: page.js("!document.documentElement.matches('.relief')"), 40)
for button in ("actb", "savedb"):
    page.press(f"#{button}")
page.press("#cc")
while page.count(".pan"):
    page.press(".pan .cl")
    time.sleep(0.4)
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
