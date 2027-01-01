# Where the map comes from

Everything on the map is served by this program. No picture or shape of it comes from another site, so nobody else learns who is looking at what.

## The world

`web/map-world.bin` and `web/map-detail.bin` are part of the program, about 1.5 MB together. `tools/map-data.py world` makes them from [Natural Earth](https://www.naturalearthdata.com), which is in the public domain:

| Shown | From |
| --- | --- |
| Coast and lakes | `land`, `lakes`, 1:50m from afar and 1:10m close by |
| Countries | `admin_0_boundary_lines_land`, `admin_0_countries` for the names |
| States of the USA, Canada, Mexico, Brazil and Australia | `admin_1_states_provinces_lines`, `admin_1_states_provinces` for the names |
| Counties of the USA | `admin_2_counties` |
| Main roads | `roads` |
| Towns | `populated_places` |

It shows borders the way Natural Earth does: who is in control, not who should be. The globe's own coast in `web/land.ts` is Natural Earth's as well.

These shapes are right to about a kilometer. Without more, the map can be zoomed in to about 40 meters for a pixel.

## Around your station

```sh
tools/map-data.py region --data data              # the grid square from the settings page
tools/map-data.py region --data data --grid FN42
```

This downloads some 100 MB once, keeps them in `~/.cache/cqusdr-map`, and writes a few megabytes to `data/map`: a file for each square of about 200 km that comes within 300 km of your grid square. Restart the server to use them. Delete the folder to be without.

It works for the United States, with sources from the US Census Bureau. As works of the federal government they are in the public domain:

| Shown | From |
| --- | --- |
| Main and other highways | TIGER/Line 2023, `PRISECROADS` |
| Lakes and rivers of 0.3 square kilometers and more | TIGER/Line 2023, `AREAWATER` |
| Counties, states and coast | Cartographic boundary files 2023, 1:500,000 |
| Towns | Gazetteer files 2023, and the population estimates of 2023, which say which are larger |

What lies across the border still comes from Natural Earth. Small streets are left out.

The download tells the Census Bureau's server which states and counties you ask for. Visitors only ever talk to your server.

## Where the station is

The page learns the first four characters of the grid square, such as FN42, which is an area of about 100 by 150 km. The map shows that square, and distances are given from its middle. More characters stay on the server. Without a grid square in the settings, under "Station", the map says nothing about the station.

## Markers

The owner can mark up to 2,000 places for everyone, under "Show" in World. They are kept in `markers.json` in the data folder, and go into a backup. Everyone who is let in sees exactly where they are, so think before you mark your home.

"Import a list" reads a file; the server asks no other site for one:

- A table saved as CSV. Its first line names the columns: `name`, and `latitude` and `longitude` or `grid`. `kind` (repeater, club, tower, home or receiver), `note` and `link` are used if they are there.
- Other people's receivers: open <https://www.receiverbook.de/map> in your browser, save the page, and choose that file. The site offers no list of its own, and may change its page at any time.

What came from a file leaves after a year, unless a file names it again or you change it. If there isn't room for all, those nearest to the middle of your four-character square are kept. A directory's list of what is near you shows roughly where you are, whatever the server does. A link is only opened when somebody presses it.

## The files

Gzip around: the four bytes `CQM1`, then one block after another. All numbers are whole and written seven bits to a byte, the lowest first. A block starts with its level, kind, column, row and length in bytes. Levels divide the world like other web maps, in Web Mercator, into 2^level squares each way; the ones used are 3, 5, 6 and, around the station, 10.

| Kind | What |
| --- | --- |
| 0, 1 | Land and lakes, as rings |
| 2, 3, 4 | Borders of countries, states and counties |
| 5, 6 | Main and other roads |
| 7 | Names |

A line is its number of points and then each point as the difference from the one before, in 4096ths of a square, with the sign in the lowest bit. A name is its sort (0 country, 1 state, 2 town), its rank (0 matters most), its place in the square, its length in bytes and its letters.
