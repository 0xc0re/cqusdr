#!/usr/bin/env python3
"""Writes down which elements web/index.html has, so that the types know them by their ids: web/types/elements.d.ts.

    tools/page-ids.py            write it, if it says something else
    tools/page-ids.py --check    fail if it does

tools/types.sh runs it. What the page makes for itself later isn't there, and so $('id') refuses it.
"""
import html.parser, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TABLE = "web/types/elements.d.ts"
HEAD = """// The elements of web/index.html by their ids, for $() of web/util.ts. Written by tools/types.sh; do not edit.
interface PageElements {
"""


class Ids(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self.found, self.twice, self.drawing = {}, [], 0

    def handle_starttag(self, tag, attributes):
        self.drawing += tag == "svg"
        name = dict(attributes).get("id")
        if name in self.found:
            self.twice.append(name)
        elif name:
            self.found[name] = ("SVG" if self.drawing else "HTML", tag)

    def handle_startendtag(self, tag, attributes):
        self.handle_starttag(tag, attributes)
        self.handle_endtag(tag)

    def handle_endtag(self, tag):
        self.drawing -= tag == "svg"


def main(check):
    page = Ids()
    page.feed((ROOT / "web/index.html").read_text())
    if page.twice:
        sys.exit(f"FAIL web/index.html has more than one element called {', '.join(page.twice)}")
    lines = [f"  {name if name.isidentifier() else repr(name)}: {kind}ElementTagNameMap['{tag}'];\n" for name, (kind, tag) in sorted(page.found.items())]
    text, file = HEAD + "".join(lines) + "}\n", ROOT / TABLE
    if file.exists() and file.read_text() == text:
        return
    if check:
        sys.exit(f"{TABLE} is out of date: run tools/types.sh")
    file.write_text(text)
    print(f"{TABLE} is written anew")


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(__doc__.strip())
    main(sys.argv[1:] == ["--check"])
