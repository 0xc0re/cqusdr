#!/usr/bin/env python3
"""Makes the maps of the World view from public-domain sources. Standard library only.

    tools/map-data.py region [--grid FN42] [--data data] [--km 300]
        Roads, counties, water and towns around your station, for the United
        States. Downloads some 100 MB from the US Census Bureau once, and writes
        a few megabytes to DATA/map. Restart the server afterwards. Without
        --grid it takes the grid square from DATA/station.toml.

    tools/map-data.py world
        Makes web/map-world.bin and web/map-detail.bin again, which are part of
        the program. Only needed when Natural Earth has news.

docs/map-data.md describes the sources and the files.
"""
import argparse, collections, csv, gzip, io, math, os, pathlib, struct, sys, tomllib, urllib.request, zipfile

NATURAL_EARTH = "https://naciscdn.org/naturalearth/"
CENSUS = "https://www2.census.gov/"
YEAR = 2023
LARGEST = 300 << 20  # of one download
EXTENT, BUFFER = 4096, 32  # units across a tile, and how far shapes reach over its edge
LAND, LAKE, COUNTRY, STATE, COUNTY, MAIN, SECOND, PLACE = range(8)
EARTH_KM = 6371.0


# ---------- reading ----------
class Refused(Exception):
    """The site answers with a page of its own instead of the file."""


class Files:
    def __init__(self, folder):
        self.folder = pathlib.Path(folder)
        self.folder.mkdir(parents=True, exist_ok=True)

    def get(self, url):
        """The content of a file, downloaded only the first time."""
        path = self.folder / url.split("://")[1].replace("/", "_")
        if not path.exists():
            print("downloading", url, flush=True)
            request = urllib.request.Request(url, headers={"User-Agent": "map-data"})
            with urllib.request.urlopen(request, timeout=120) as reply:
                if reply.headers.get_content_type() == "text/html":
                    raise Refused(f"{url} was refused by the site")
                data, whole = reply.read(LARGEST + 1), reply.headers.get("Content-Length")
            if len(data) > LARGEST:
                sys.exit(f"{url} is larger than expected")
            if whole and len(data) != int(whole) or url.endswith(".zip") and not zipfile.is_zipfile(io.BytesIO(data)):
                sys.exit(f"{url} did not arrive whole. Run this again; what is here already is kept.")
            new = path.with_suffix(".new")
            new.write_bytes(data)
            new.rename(path)
        return path.read_bytes()

    def shapes(self, url, encoding="utf-8"):
        """The rings, lines or points of a zipped shapefile, each with its table row."""
        with zipfile.ZipFile(io.BytesIO(self.get(url))) as archive:
            name = next(n for n in archive.namelist() if n.endswith(".shp"))
            shp, table = archive.read(name), rows(archive.read(name[:-3] + "dbf"), encoding)
        at, out = 100, []
        for row in table:
            size = struct.unpack_from(">i", shp, at + 4)[0] * 2
            kind = struct.unpack_from("<i", shp, at + 8)[0]
            if kind == 1:
                out.append((row, [[struct.unpack_from("<2d", shp, at + 12)]]))
            elif kind in (3, 5):
                parts, points = struct.unpack_from("<2i", shp, at + 44)
                starts = [*struct.unpack_from(f"<{parts}i", shp, at + 52), points]
                numbers = struct.unpack_from(f"<{points * 2}d", shp, at + 52 + parts * 4)
                both = list(zip(numbers[::2], numbers[1::2]))
                out.append((row, [both[a:b] for a, b in zip(starts, starts[1:])]))
            at += 8 + size
        return out


def rows(dbf, encoding):
    count, head, length = struct.unpack_from("<IHH", dbf, 4)
    fields, at, offset = [], 32, 1
    while dbf[at] != 13:
        fields.append((dbf[at:at + 11].split(b"\0")[0].decode().upper(), offset, dbf[at + 16]))
        offset += dbf[at + 16]
        at += 32
    for n in range(count):
        row = dbf[head + n * length:head + (n + 1) * length]
        yield {name: row[a:a + size].decode(encoding, "replace").strip(" \0") for name, a, size in fields}


# ---------- shapes ----------
def flat(lon, lat):
    """Web Mercator, 0 to 1 across the world and down from 85 degrees north."""
    lat = math.radians(max(-85.0511287798, min(85.0511287798, lat)))
    return (lon + 180) / 360, .5 - math.asinh(math.tan(lat)) / math.tau


def simpler(line, off):
    """Leaves out points that are less than `off` from the line without them."""
    if len(line) < 3:
        return line
    keep, todo = {0, len(line) - 1}, [(0, len(line) - 1)]
    if line[0] == line[-1]:  # a ring: start with the point farthest away
        (x, y), far = line[0], 0
        middle = max(range(len(line)), key=lambda i: (line[i][0] - x) ** 2 + (line[i][1] - y) ** 2)
        keep.add(middle)
        todo = [(0, middle), (middle, len(line) - 1)]
    while todo:
        a, b = todo.pop()
        (ax, ay), (bx, by) = line[a], line[b]
        dx, dy = bx - ax, by - ay
        length, most, where = dx * dx + dy * dy, off * off, None
        for i in range(a + 1, b):
            x, y = line[i][0] - ax, line[i][1] - ay
            along = max(0, min(1, (x * dx + y * dy) / length)) if length else 0
            x, y = x - along * dx, y - along * dy
            if x * x + y * y > most:
                most, where = x * x + y * y, i
        if where:
            keep.add(where)
            todo += [(a, where), (where, b)]
    return [line[i] for i in sorted(keep)]


def joined(lines):
    """Joins lines that continue each other, so that fewer points have to be kept."""
    ends = collections.defaultdict(list)
    for n, line in enumerate(lines):
        ends[line[0]].append(n)
        ends[line[-1]].append(n)
    used, out = set(), []

    def follow(line):
        while len(near := ends[line[-1]]) == 2:
            n = next((n for n in near if n not in used), None)
            if n is None:
                break
            used.add(n)
            line += lines[n][1:] if lines[n][0] == line[-1] else lines[n][-2::-1]
        return line

    for n, line in enumerate(lines):
        if n not in used:
            used.add(n)
            out.append(follow(follow(list(line))[::-1]))
    return out


def edges(rings):
    for ring in rings:
        ring = [(round(x, 6), round(y, 6)) for x, y in ring]
        yield from ((a, b) for a, b in zip(ring, ring[1:]) if a != b)


def merged(rings):
    """The rings around areas that share their borders, once those borders are gone."""
    all = collections.Counter(edges(rings))
    after = collections.defaultdict(list)
    for (a, b), n in all.items():
        if n > all.get((b, a), 0):
            after[a].append(b)
    out = []
    for start in after:
        while after[start]:
            ring = [start]
            while after.get(ring[-1]):
                ring.append(after[ring[-1]].pop())
            if ring[0] == ring[-1]:
                out.append(ring)
    return out


def borders(areas):
    """Lines between areas, from rings that share their points. `areas` has a name for each
    list of rings. Gives lists of lines within and between `name[:1]`; the coast has only one side."""
    sides = collections.defaultdict(list)
    for name, rings in areas:
        for a, b in edges(rings):
            sides[min(a, b), max(a, b)].append(name)
    within = [e for e, names in sides.items() if len(names) == 2 and names[0][:1] == names[1][:1]]
    between = [e for e, names in sides.items() if len(names) == 2 and names[0][:1] != names[1][:1]]
    return joined(within), joined(between)


def cut(points, axis, edge, above, closed):
    """The parts of a line or ring on one side of an edge."""
    inside = (lambda p: p[axis] >= edge) if above else (lambda p: p[axis] <= edge)

    def crossing(a, b):
        t = (edge - a[axis]) / (b[axis] - a[axis])
        other = a[1 - axis] + t * (b[1 - axis] - a[1 - axis])
        return (edge, other) if axis == 0 else (other, edge)

    parts, now, before = [], [], None
    for p in points:
        if before and inside(p) != inside(before):
            now.append(crossing(before, p))
            if not closed and not inside(p):
                parts.append(now)
                now = []
        if inside(p):
            now.append(p)
        before = p
    if closed and now and now[0] != now[-1]:
        now.append(now[0])
    return [*parts, now] if now else parts


def spread(points, z, closed, only=None, x=0, y=0, level=0):
    """Cuts a shape into tiles: yields x, y and the part in each."""
    over = BUFFER / EXTENT / 2 ** z
    size = 1 / 2 ** level
    parts = [points]
    for axis, low in ((0, x * size), (1, y * size)):
        for edge, above in ((low - over, True), (low + size + over, False)):
            parts = [q for p in parts for q in cut(p, axis, edge, above, closed) if len(q) > (3 if closed else 1)]
    if only and level == only[0] and (x, y) not in only[1]:
        return
    for part in parts:
        if level == z:
            yield x, y, part
        else:
            for dx, dy in ((0, 0), (1, 0), (0, 1), (1, 1)):
                yield from spread(part, z, closed, only, x * 2 + dx, y * 2 + dy, level + 1)


# ---------- writing ----------
def number(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    out.append(n)
    return bytes(out)


class Tiles:
    """Shapes by tile, and how they are written. web/map-data.ts reads them."""

    def __init__(self, only=None):
        self.only, self.lines, self.places = only, collections.defaultdict(list), collections.defaultdict(list)

    def add(self, z, kind, lines, off, closed=False):
        """`off` is how far a line may be from where it was, in degrees."""
        over = BUFFER / EXTENT / 2 ** z
        for line in lines:
            line = [flat(*p) for p in line]
            if closed:
                # Shapes cut at the edge of the world go a little over it, so the cut is not seen as a coast.
                line = [(-over if u < 1e-7 else 1 + over if u > 1 - 1e-7 else u, 1 + over if v > 1 - 1e-7 else v) for u, v in line]
            for x, y, part in spread(simpler(line, off / 360), z, closed, self.only):
                units = [(round((u * 2 ** z - x) * EXTENT), round((v * 2 ** z - y) * EXTENT)) for u, v in part]
                units = [p for i, p in enumerate(units) if not i or p != units[i - 1]]
                if len(units) > (3 if closed else 1):
                    self.lines[z, kind, x, y].append(units)

    def add_place(self, z, lon, lat, sort, rank, name):
        """`sort` is 0 for a country, 1 for a state and 2 for a town; the lowest ranks matter most."""
        u, v = flat(lon, lat)
        x, y = min(2 ** z - 1, int(u * 2 ** z)), min(2 ** z - 1, int(v * 2 ** z))
        if self.only and (x >> z - self.only[0], y >> z - self.only[0]) not in self.only[1]:
            return
        self.places[z, PLACE, x, y].append((rank, sort, round((u * 2 ** z - x) * EXTENT), round((v * 2 ** z - y) * EXTENT), name))

    def bytes(self, wanted=lambda z, x, y: True):
        out = [b"CQM1"]
        for key, lines in sorted(self.lines.items()):
            if not wanted(key[0], *key[2:]):
                continue
            body, x, y = bytearray(), 0, 0
            for line in lines:
                line = line[:-1] if key[1] in (LAND, LAKE) else line
                body += number(len(line))
                for a, b in line:
                    for d in (a - x, b - y):
                        body += number(d * 2 if d >= 0 else -d * 2 - 1)
                    x, y = a, b
            out += [*map(number, key), number(len(body)), bytes(body)]
        for key, places in sorted(self.places.items()):
            if not wanted(key[0], *key[2:]):
                continue
            body = bytearray()
            for rank, sort, x, y, name in sorted(places):
                name = name.encode()[:80].decode(errors="ignore").encode()
                body += number(sort) + number(rank) + number(x) + number(y) + number(len(name)) + name
            out += [*map(number, key), number(len(body)), bytes(body)]
        return gzip.compress(b"".join(out), 9, mtime=0)


def rank_of(people):
    return next((n for n, least in enumerate((5e6, 1e6, 3e5, 1e5, 3e4, 1e4, 3e3, 1e3)) if people >= least), 8)


def write(path, data):
    new = path.with_name(path.name + ".new")
    new.write_bytes(data)
    new.rename(path)
    print(f"{path}: {len(data) / 1000:.0f} kB")


# ---------- the world ----------
def lines_of(shapes, wanted=lambda row: True):
    return [line for row, lines in shapes if wanted(row) for line in lines]


def degrees_across(ring):
    xs, ys = [p[0] for p in ring], [p[1] for p in ring]
    return max(max(xs) - min(xs), max(ys) - min(ys))


def world(files, folder):
    ne = lambda scale, kind, name: files.shapes(f"{NATURAL_EARTH}{scale}/{kind}/ne_{scale}_{name}.zip")
    road = lambda *kinds: lambda row: row["TYPE"] in kinds
    main = road("Major Highway", "Beltway", "Bypass")
    roads = ne("10m", "cultural", "roads")
    countries, towns = ne("50m", "cultural", "admin_0_countries"), ne("10m", "cultural", "populated_places")
    known = ("USA", "CAN", "MEX", "AUS", "BRA")  # large countries whose states help to find one's way
    states = [(float(r["LONGITUDE"]), float(r["LATITUDE"]), 1, 3 if r["ADM0_A3"] == "USA" else 4, r["NAME"])
              for r, _ in ne("10m", "cultural", "admin_1_states_provinces") if r["ADM0_A3"] in known]

    tiles = Tiles()
    land = lines_of(ne("50m", "physical", "land"))
    lakes = lines_of(ne("50m", "physical", "lakes"))
    borders_50 = lines_of(ne("50m", "cultural", "admin_0_boundary_lines_land"))
    states_50 = lines_of(ne("50m", "cultural", "admin_1_states_provinces_lines"), lambda r: r["ADM0_A3"] in known)
    for z, off, least in ((3, .03, .15), (5, .006, .05)):
        big = lambda rings: [r for r in rings if degrees_across(r) > least]
        tiles.add(z, LAND, big(land), off, True)
        tiles.add(z, LAKE, big(lakes), off, True)
        tiles.add(z, COUNTRY, borders_50, off)
        tiles.add(z, STATE, states_50, off)
    tiles.add(5, MAIN, joined(lines_of(roads, lambda r: main(r) and int(r["SCALERANK"] or 9) <= 5)), .016)
    named = [(row, float(row["LABEL_X"]), float(row["LABEL_Y"])) for row, _ in countries]
    for z in (3, 5):
        for row, lon, lat in named:
            tiles.add_place(z, lon, lat, 0, int(float(row["LABELRANK"])), row["NAME"])
        for state in states:
            tiles.add_place(z, *state)
        for row, ((place,),) in towns:
            if (rank := rank_of(float(row["POP_MAX"]))) <= (2 if z == 3 else 4):
                tiles.add_place(z, *place, 2, rank, row["NAME"])
    write(folder / "map-world.bin", tiles.bytes())

    tiles, off = Tiles(), .007
    small = lambda rings, least: [r for r in rings if degrees_across(r) > least]
    tiles.add(6, LAND, small(lines_of(ne("10m", "physical", "land")), .025), off, True)
    tiles.add(6, LAKE, small(lines_of(ne("10m", "physical", "lakes")), .06), off, True)
    tiles.add(6, COUNTRY, joined(lines_of(ne("10m", "cultural", "admin_0_boundary_lines_land"))), off)
    state = lines_of(ne("10m", "cultural", "admin_1_states_provinces_lines"), lambda r: r["ADM0_A3"] in known)
    tiles.add(6, STATE, joined(state), off)
    counties, _ = borders([((row["REGION"], row["CODE_LOCAL"]), rings) for row, rings in ne("10m", "cultural", "admin_2_counties")])
    tiles.add(6, COUNTY, counties, off)
    tiles.add(6, MAIN, joined(lines_of(roads, main)), .009)
    tiles.add(6, SECOND, joined(lines_of(roads, lambda r: r["TYPE"] == "Secondary Highway" and int(r["SCALERANK"] or 9) <= 8)), .018)
    for state in states:
        tiles.add_place(6, *state)
    for row, ((place,),) in towns:
        tiles.add_place(6, *place, 2, rank_of(float(row["POP_MAX"])), row["NAME"])
    write(folder / "map-detail.bin", tiles.bytes())


# ---------- around the station ----------
def middle_of(grid):
    g = grid.upper()
    if len(g) not in (4, 6) or not ("A" <= g[0] <= "R" and "A" <= g[1] <= "R" and g[2:4].isdigit()):
        sys.exit("A grid square looks like FN42.")
    return (ord(g[0]) - 65) * 20 + int(g[2]) * 2 - 179, (ord(g[1]) - 65) * 10 + int(g[3]) - 89.5


def apart(lon, lat, lon2, lat2):
    a, b, d = math.radians(lat), math.radians(lat2), math.radians(lon2 - lon)
    return EARTH_KM * math.acos(max(-1, min(1, math.sin(a) * math.sin(b) + math.cos(a) * math.cos(b) * math.cos(d))))


def degrees(z, x, y):
    return x / 2 ** z * 360 - 180, math.degrees(math.atan(math.sinh(math.pi * (1 - 2 * y / 2 ** z))))


def cells_near(lon, lat, km):
    """Squares of level 7 that come closer than this."""
    out = {}
    for x in range(128):
        for y in range(128):
            west, north = degrees(7, x, y)
            east, south = degrees(7, x + 1, y + 1)
            near = min(max(lon, west), east), min(max(lat, south), north)
            if apart(lon, lat, *near) <= km:
                out[x, y] = west, south, east, north
    return out


class Inside:
    """Says whether a point is in one of many areas."""

    def __init__(self, rings):
        self.boxes = [(min(p[0] for p in r), min(p[1] for p in r), max(p[0] for p in r), max(p[1] for p in r), r) for r in rings]

    def __call__(self, x, y):
        inside = False
        for west, south, east, north, ring in self.boxes:
            if west <= x <= east and south <= y <= north:
                for (ax, ay), (bx, by) in zip(ring, ring[1:]):
                    if (ay > y) != (by > y) and x < (bx - ax) * (y - ay) / (by - ay) + ax:
                        inside = not inside
        return inside


SUFFIXES = (" city and borough", " consolidated government", " metropolitan government", " unified government", " municipality", " borough", " village", " township", " city", " town", " CDP")
IN_TOWNS = {"09", "23", "25", "33", "44", "50"}  # in New England the towns are the parts of the counties


def region(files, data, grid, km):
    lon, lat = middle_of(grid)
    cells = cells_near(lon, lat, km)
    touches = lambda xs, ys: any(max(xs) > w and min(xs) < e and max(ys) > s and min(ys) < n for w, s, e, n in cells.values())
    near = lambda line: touches([p[0] for p in line], [p[1] for p in line])
    counties = [(row, rings) for row, rings in files.shapes(f"{CENSUS}geo/tiger/GENZ{YEAR}/shp/cb_{YEAR}_us_county_500k.zip") if any(map(near, rings))]
    if not counties:
        sys.exit("The detailed sources know only the United States. The map of the world is all there is here.")
    here = Inside([r for _, rings in counties for r in rings])
    tiles, z = Tiles((7, set(cells))), 10
    within, between = borders([((row["STATEFP"], row["COUNTYFP"]), rings) for row, rings in counties])
    tiles.add(z, COUNTY, within, .0003)
    tiles.add(z, STATE, between, .0003)

    main, second = [], []
    for fips in sorted({row["STATEFP"] for row, _ in counties}):
        for row, lines in files.shapes(f"{CENSUS}geo/tiger/TIGER{YEAR}/PRISECROADS/tl_{YEAR}_{fips}_prisecroads.zip"):
            wide = row["MTFCC"] == "S1100" or row["RTTYP"] in ("I", "U")
            (main if wide else second).extend(filter(near, lines))
    tiles.add(z, MAIN, joined(main), .0002)
    tiles.add(z, SECOND, joined(second), .0003)

    water = []
    for row, rings in counties:
        if any(map(near, rings)):
            name = f"tl_{YEAR}_{row['STATEFP']}{row['COUNTYFP']}_areawater.zip"
            try:
                lakes = files.shapes(f"{CENSUS}geo/tiger/TIGER{YEAR}/AREAWATER/{name}")
            except Refused as why:
                print(f"{why}. The map goes without the lakes of {row['NAME']} County.")
                continue
            for lake, parts in lakes:
                if int(lake["AWATER"]) > 300_000 and lake["MTFCC"] not in ("H2051", "H2053"):  # bays and the sea are on the map already
                    water += filter(near, parts)
    tiles.add(z, LAKE, water, .0003, True)

    people = {}
    text = files.get(f"{CENSUS}programs-surveys/popest/datasets/2020-{YEAR}/cities/totals/sub-est{YEAR}.csv").decode("latin-1")
    for row in csv.DictReader(io.StringIO(text)):
        if row["SUMLEV"] == "162":
            people[row["STATE"] + row["PLACE"]] = int(row[f"POPESTIMATE{YEAR}"])
        elif row["SUMLEV"] == "061" and row["STATE"] in IN_TOWNS:
            people[row["STATE"] + row["COUNTY"] + row["COUSUB"]] = int(row[f"POPESTIMATE{YEAR}"])
    seen = set()
    for kind in ("place", "cousubs"):
        name = f"{YEAR}_Gaz_{kind}_national"
        with zipfile.ZipFile(io.BytesIO(files.get(f"{CENSUS}geo/docs/maps-data/data/gazetteer/{YEAR}_Gazetteer/{name}.zip"))) as archive:
            text = archive.read(archive.namelist()[0]).decode("utf-8", "replace")
        for row in csv.DictReader(io.StringIO(text), delimiter="\t"):
            row = {k.strip(): v.strip() for k, v in row.items() if k and v}
            if kind == "cousubs" and row["GEOID"][:2] not in IN_TOWNS or "not defined" in row["NAME"]:
                continue
            town = next((row["NAME"][:-len(s)] for s in SUFFIXES if row["NAME"].endswith(s)), row["NAME"])
            town = town.removesuffix(" Town")
            if (row["USPS"], town) not in seen:
                seen.add((row["USPS"], town))
                tiles.add_place(z, float(row["INTPTLONG"]), float(row["INTPTLAT"]), 2, rank_of(people.get(row["GEOID"], 0)), town)

    # What lies across the border comes from the map of the world.
    ne = lambda kind, name: files.shapes(f"{NATURAL_EARTH}10m/{kind}/ne_10m_{name}.zip")
    lines = lines_of(ne("cultural", "admin_0_boundary_lines_land"))
    others = [p for row, ((p,),) in ne("cultural", "populated_places") if row["ADM0_A3"] != "USA"]
    others += [p for row, parts in ne("cultural", "roads") if row["SOV_A3"] != "USA" for part in parts for p in part]
    ours = {cell for cell, (w, s, e, n) in cells.items() if not any(w <= x <= e and s <= y <= n for x, y in [*others, *(p for l in lines for p in l)])}
    if ours:  # the counties also give a finer coast, but only where all land is theirs
        coast = Tiles((7, ours))
        coast.add(z, LAND, merged([r for _, rings in counties for r in rings]), .0003, True)
        tiles.lines.update(coast.lines)
    abroad = lambda lines: [l for l in lines if near(l) and not here(*l[len(l) // 2])]
    roads = ne("cultural", "roads")
    tiles.add(z, MAIN, abroad(lines_of(roads, lambda r: r["TYPE"] in ("Major Highway", "Beltway", "Bypass"))), .001)
    tiles.add(z, SECOND, abroad(lines_of(roads, lambda r: r["TYPE"] == "Secondary Highway")), .001)
    tiles.add(z, STATE, abroad(lines_of(ne("cultural", "admin_1_states_provinces_lines"), lambda r: r["ADM0_A3"] != "USA")), .001)
    tiles.add(z, COUNTRY, filter(near, lines), .001)
    for row, ((place,),) in ne("cultural", "populated_places"):
        if row["ADM0_A3"] != "USA":
            tiles.add_place(z, *place, 2, rank_of(float(row["POP_MAX"])), row["NAME"])

    folder = pathlib.Path(data) / "map"
    folder.mkdir(parents=True, exist_ok=True)
    names = set()
    for x, y in sorted(cells):
        names.add(name := f"7-{x}-{y}.bin")
        write(folder / name, tiles.bytes(lambda z, a, b: (a >> z - 7, b >> z - 7) == (x, y)))
    for old in folder.glob("7-*.bin"):
        if old.name not in names:
            old.unlink()
    print("Restart the server to use them.")


def main():
    root = pathlib.Path(__file__).resolve().parent.parent
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("what", choices=("region", "world"))
    options.add_argument("--grid")
    options.add_argument("--data", default=root / "data", type=pathlib.Path)
    options.add_argument("--km", default=300, type=int)
    options.add_argument("--cache", default=pathlib.Path(os.environ.get("XDG_CACHE_HOME", pathlib.Path.home() / ".cache")) / "cqusdr-map")
    options = options.parse_args()
    files = Files(options.cache)
    if options.what == "world":
        return world(files, root / "web")
    grid, station = options.grid, options.data / "station.toml"
    if not grid and station.exists():
        grid = tomllib.loads(station.read_text()).get("grid")
    if not grid:
        sys.exit("Say where your station is: --grid FN42")
    if not 10 <= options.km <= 600:
        sys.exit("--km goes from 10 to 600.")
    region(files, options.data, grid, options.km)


if __name__ == "__main__":
    try:
        main()
    except Refused as why:
        sys.exit(f"{why}. Try again another day; what is here already is kept.")
