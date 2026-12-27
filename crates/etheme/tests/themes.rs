//! Whole themes: a made-up one, hostile ones, and the owner's own if they are here.

use cq_etheme::{Color, Effect, Error, Imported, Theme, Tile, import};
use std::{collections::BTreeMap, io::Write, path::PathBuf};

const PICTURE: &str =
    r##"/* XPM */ static char *p[] = { "4 4 2 1", "a c #204060", "b c #80a0c0", "abba", "aaaa", "aaaa", "abba" };"##;

/// `links` are symbolic ones: where and what to.
fn packed(files: &[(&str, &str)], links: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (path, content) in files {
        let mut header = tar::Header::new_ustar();
        header.set_size(content.len() as u64);
        // Written past the library, which would refuse the paths of an attacker.
        header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        header.set_cksum();
        tar.append(&header, content.as_bytes()).expect("a file");
    }
    for (path, target) in links {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        tar.append_link(&mut header, path, target).expect("a link");
    }
    zipped(&tar.into_inner().expect("an archive"))
}

fn zipped(bytes: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(bytes).expect("zips");
    gz.finish().expect("zips")
}

const BORDERS: &str = r#"
#include <definitions>
/* #include "nowhere.cfg" */
#define SIDE 5
#define LOOK(name) name
#define CORNER(what, does, at) BEGIN_BORDER_PART(what, 0, 8, 0, 8); \
  BORDER_PART_ACTION(does); BORDER_PART_REGION(-1, 0, at, 0, 2, -1, 0, at, 0, 9); \
  END_BORDER_PART
BEGIN_BORDER("SMALL", 1, 1, 1, 1)
END_BORDER
__BORDER __BGN
  __NAME DEFAULT
  __BORDER_SIZE_LEFT SIDE; __BORDER_SIZE_RIGHT 6
  __BORDER_SIZE_TOP 20
#if 0
  __BORDER_SIZE_BOTTOM 99
#endif
  __BORDER_SIZE_BOTTOM 7
  #include "pieces.cfg"
"#;
/// Continues the border that the other file began.
const PIECES: &str = r#"
  __BORDER_PART
  __BGN
    __ICLASS LOOK(TOP)
    __ACLASS ACTION_MOVE
    __TCLASS WORDS
    __FLAGS __FLAG_TITLE
    __TOPLEFT_X_ABSOLUTE 10
    __BOTTOMRIGHT_X_PERCENTAGE 1024; __BOTTOMRIGHT_X_ABSOLUTE -10
    __BOTTOMRIGHT_Y_ABSOLUTE 19
    __KEEP_WHEN_SHADED __ON
  __END
  CORNER("SHUT", MY_KILL, 1)
  CORNER(GONE, ACTION_ICONIFY, 9)
  __BORDER_PART __BGN
    __ICLASS TOP
    __ACLASS MY_PULL
    __TOPLEFT_ORIGIN 0
    __BOTTOMRIGHT_ORIGIN 7
  __END
__END
"#;
const LOOKS: &str = r#"
__ICLASS __BGN
  __NAME "TOP"
  __NORMAL "art/"a".xpm"
  __EDGE_SCALING 1 9 2 2
  __NORMAL_ACTIVE "art/linked.xpm"
  __FILLRULE __TILE_H
  __PADDING 3 4 5 6
__END
BEGIN_IMAGE(SHUT)
  IMAGE_NORMAL("art/a.xpm", __STRETCH, 0, 0, 0, 0)
  IMAGE_CLICKED_ACTIVE("art/b.xpm", __STRETCH, 1, 1, 1, 1)
END_IMAGE
__ICLASS GONE __BGN
  __NORMAL "../../etc/passwd"
__END
"#;
const TEXTS: &str = "__TCLASS __BGN\n__NAME WORDS\n__NORMAL_ACTIVE font\n__DRAWING_EFFECT __EFFECT_SHADOW\n__FORGROUND_COLOR 1 2 3\n\
    __BACKGROUND_COLOR 250 251 999\n__NORMAL font\n__FORGROUND_COLOR 9 9 9\n__JUSTIFICATION 1024\n__END";
const ACTIONS: &str =
    "__ACLASS __BGN\n__NAME MY_KILL\n__ACTION __A_KILL_NG\n__END\n__ACLASS MY_PULL __BGN\n__ACTION __A_RESIZE_V\n__END";

fn made_up() -> Imported {
    let files = [
        ("Made-up/borders.cfg", BORDERS),
        ("Made-up/pieces.cfg", PIECES),
        ("Made-up/imageclasses.cfg", LOOKS),
        ("Made-up/textclasses.cfg", TEXTS),
        ("Made-up/actionclasses.cfg", ACTIONS),
        ("Made-up/art/a.xpm", PICTURE),
        ("Made-up/art/b.xpm", PICTURE),
    ];
    import(&packed(&files, &[("Made-up/art/linked.xpm", "../art/b.xpm")]), " Made\nup ").expect("a theme")
}

#[test]
fn a_made_up_theme_becomes_a_frame() {
    let Imported { theme, pictures, notes } = made_up();
    let b = theme.borders;
    assert_eq!((theme.name.as_str(), b.left, b.right, b.top, b.bottom), ("Made up", 5, 6, 20, 7));

    let [top, shut, gone, pull] = &theme.parts[..] else { panic!("{:?}", theme.parts) };
    assert!(top.is_title && !top.vertical && top.keep_when_shaded && top.button.is_none());
    assert_eq!((top.tl_xa, top.br_xp, top.br_xa, top.br_ya, top.justification), (10, 1024, -10, 19, 1024));
    assert_eq!((top.pad_left, top.pad_right, top.pad_top, top.pad_bottom), (3, 4, 5, 6));
    // The picture is 4 by 4, so its edges had to give way.
    let normal = &top.img["normal"];
    assert_eq!((normal.0.as_str(), normal.1, normal.2, normal.3, normal.4), ("top_normal.png", 2, 3, 2, 1));
    assert_eq!(top.img["normalActive"].0, "top_normal_active.png");
    assert_eq!(top.tile, BTreeMap::from([("normalActive".into(), Tile::Across)]));

    assert_eq!(
        (shut.button.as_deref(), shut.action.as_str(), shut.max_w, shut.tl_xa),
        (Some("close"), "ACTION_KILL", 8, 1)
    );
    assert_eq!(shut.img["hoverActive"].0, "top_normal.png", "one file is kept once");
    assert_eq!(shut.img["pressedActive"].0, "top_normal_active.png", "however it is reached");
    assert_eq!(gone.button.as_deref(), Some("minimize"));
    assert!(gone.img.is_empty());
    assert_eq!(notes, ["1 picture is missing or can't be read. Its place stays empty."]);
    assert_eq!((pull.action.as_str(), pull.tl_origin, pull.br_origin), ("ACTION_RESIZE_V", 0, -1));

    assert_eq!((theme.title.color, theme.title.effect), (Color([1, 2, 3]), Effect::Shadow));
    assert_eq!(theme.title.shade, Some(Color([250, 251, 255])));
    assert_eq!(pictures.keys().collect::<Vec<_>>(), ["top_normal.png", "top_normal_active.png"]);
    assert!(theme.pictures().all(|p| pictures[&p.0].starts_with(b"\x89PNG")));

    let json = serde_json::to_vec(&theme).expect("json");
    assert_eq!(Theme::read(&json), Ok(theme.clone()), "it can be read again");
    let script = [b"(window.CQ_THEMES ??= {})[\"x\"] = ", &json[..], b";\n"].concat();
    assert_eq!(Theme::read(&script), Ok(theme), "also the way older versions kept it");
}

#[test]
fn a_kept_theme_that_was_tampered_with_is_refused() {
    let json = serde_json::to_string(&made_up().theme).expect("json");
    for (old, new) in
        [("top_normal.png", "../x.png"), ("top_normal.png", "a\\\"b.png"), ("#010203", "red"), ("\"knob\"", "\"nob\"")]
    {
        assert!(json.contains(old));
        assert!(Theme::read(json.replace(old, new).as_bytes()).is_err(), "{new}");
    }
    let wild = Theme::read(
        json.replace("\"tlOrigin\":0", "\"tlOrigin\":3").replace("\"left\":5", "\"left\":2000000000").as_bytes(),
    );
    let wild = wild.expect("tamed");
    assert_eq!((wild.parts[3].tl_origin, wild.borders.left), (-1, 300));
}

fn error(files: &[(&str, &str)]) -> Error {
    import(&packed(files, &[]), "x").expect_err("nothing to use")
}

#[test]
fn hostile_files_are_refused_quickly() {
    let started = std::time::Instant::now();
    for junk in [&b""[..], b"PK\x03\x04", b"\x1f\x8b", b"\x1f\x8b\x08\0\0\0\0\0\0\0hello"] {
        assert!(import(junk, "x").is_err());
    }
    // A bomb: gigabytes of nothing, in effect.
    let bomb = zipped(&vec![0_u8; 200 << 20]);
    assert!(import(&bomb, "x").is_err());
    let filler = "\0".repeat(7 << 20);
    let big: Vec<_> = (0..12).map(|_| ("borders.cfg", filler.as_str())).collect();
    assert!(matches!(error(&big), Error::TooBig(_)));
    let many: Vec<_> = (0..5000).map(|_| ("borders.cfg", "")).collect();
    assert!(matches!(error(&many), Error::TooBig(_)));

    assert_eq!(error(&[("readme", "hello")]), Error::NotATheme);
    assert_eq!(error(&[("../borders.cfg", BORDERS)]), Error::NotATheme);
    assert_eq!(error(&[("borders.cfg", "")]), Error::NoFrame);

    // Macros and files that multiply, and nesting without end.
    let doubling: String = (0..60).map(|i| format!("#define A{i} A{} A{}\n", i + 1, i + 1)).collect();
    for text in [
        format!("{doubling}{}", "A0\n".repeat(50_000)),
        format!("#define E(x) {}\n{}", "x".repeat(60_000), format!("{}\n", "E() ".repeat(10_000)).repeat(20)),
        format!("#define F(x) x\n{}", format!("{}\n", "F(".repeat(30_000)).repeat(20)),
        "#include \"borders.cfg\"\n".repeat(100_000),
        "__A __BGN\n".repeat(300_000),
        "\"".repeat(1 << 20),
        "a ".repeat(1 << 20),
        "/*".repeat(1 << 20),
    ] {
        let _ = error(&[("borders.cfg", &text)]);
    }
    let tree: Vec<_> =
        (0..20).map(|i| (format!("{i}.cfg"), format!("#include \"{}.cfg\"\n", i + 1).repeat(20))).collect();
    let mut files: Vec<_> = tree.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    files.push(("borders.cfg", "#include \"0.cfg\""));
    assert!(matches!(error(&files), Error::TooBig(_)));
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

#[test]
fn links_that_go_in_circles_end() {
    let files = [("borders.cfg", BORDERS), ("pieces.cfg", PIECES), ("imageclasses.cfg", LOOKS)];
    let links = [("art/a.xpm", "b.xpm"), ("art/b.xpm", "a.xpm"), ("art/linked.xpm", "../../../etc/passwd")];
    assert_eq!(import(&packed(&files, &links), "x").expect_err("no pictures"), Error::NoFrame);
}

/// Any damaged byte must give a theme or an error, never a panic.
#[test]
fn damaged_settings_are_survived() {
    let all = [BORDERS, PIECES, LOOKS, TEXTS, ACTIONS].join("\n");
    let names = ["borders.cfg", "pieces.cfg", "imageclasses.cfg", "textclasses.cfg", "actionclasses.cfg"];
    let mut random = 1_u32;
    let mut next = |below: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as usize % below
    };
    for _ in 0..400 {
        let mut texts = [BORDERS, PIECES, LOOKS, TEXTS, ACTIONS].map(|t| t.as_bytes().to_vec());
        for _ in 0..4 {
            let text = &mut texts[next(5)];
            let (from, length) = (next(all.len()), next(40));
            let piece = &all.as_bytes()[from..(from + length).min(all.len())];
            let at = next(text.len());
            let end = (at + next(40)).min(text.len());
            text.splice(at..end, piece.iter().copied());
        }
        let texts = texts.map(|t| String::from_utf8_lossy(&t).into_owned());
        let mut files: Vec<_> = names.iter().copied().zip(texts.iter().map(String::as_str)).collect();
        files.extend([("art/a.xpm", PICTURE), ("art/b.xpm", PICTURE)]);
        if let Ok(done) = import(&packed(&files, &[]), "x") {
            let json = serde_json::to_vec(&done.theme).expect("json");
            assert_eq!(Theme::read(&json), Ok(done.theme));
        }
    }
}

/// Against what an older tool made of the same files. `CQ_THEMES_ORIGINAL` is a
/// folder with `e13.etheme` and `OldE-Black.etheme`; what they became is in its
/// `data/try/themes`, one folder each.
#[test]
fn the_owners_themes_are_at_least_as_good_as_before() {
    let Some(originals) = std::env::var_os("CQ_THEMES_ORIGINAL").map(PathBuf::from) else {
        eprintln!("skipped: CQ_THEMES_ORIGINAL is not set");
        return;
    };
    let converted = originals.join("data/try/themes");
    for (file, slug) in [("e13.etheme", "e13"), ("OldE-Black.etheme", "olde-black")] {
        let folder = converted.join(slug);
        let (Ok(original), Ok(old)) = (std::fs::read(originals.join(file)), std::fs::read(folder.join("theme.js")))
        else {
            eprintln!("skipped {slug}: it is not here");
            continue;
        };
        let old = Theme::read(&old).expect("the old one");
        let Imported { theme: new, pictures, notes } = import(&original, &old.name).expect("a theme");
        assert_eq!(notes, [""; 0], "{slug}");
        assert_eq!(new.borders, old.borders, "{slug}");
        assert_eq!((new.title.color, new.title.effect), (old.title.color, old.title.effect), "{slug}");
        assert_eq!(new.parts, old.parts, "{slug}");
        let decoded = |file: &[u8]| {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
            decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
            let mut reader = decoder.read_info().expect("a picture");
            let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
            reader.next_frame(&mut pixels).expect("pixels");
            // What can't be seen may have any color.
            pixels.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] == 0).for_each(|p| p.fill(0));
            (reader.info().size(), pixels)
        };
        for picture in new.pictures() {
            let before = std::fs::read(folder.join(&picture.0)).expect("the old picture");
            assert!(decoded(&pictures[&picture.0]) == decoded(&before), "{slug}: {} looks different", picture.0);
        }
        for (name, states) in &old.widgets {
            for (state, was) in states {
                let now = &new.widgets[name][state];
                assert_eq!((&now.img, now.size, now.ink), (&was.img, was.size, was.ink), "{slug}: {name} {state}");
                let away = now.bg.0.iter().zip(was.bg.0).map(|(a, b)| a.abs_diff(b)).max();
                assert!(away <= Some(20), "{slug}: {name} {state} is {:?} and was {:?}", now.bg, was.bg);
            }
        }
    }
}

/// A setting nested once for each of these would take the whole server down.
#[test]
fn thousands_of_nots_are_only_counted() {
    let bottom_of = |condition: &str| {
        let borders = BORDERS.replace("#if 0", &format!("#if {condition}"));
        let files = [
            ("T/borders.cfg", borders.as_str()),
            ("T/pieces.cfg", PIECES),
            ("T/imageclasses.cfg", LOOKS),
            ("T/art/a.xpm", PICTURE),
        ];
        import(&packed(&files, &[]), "T").expect("a theme").theme.borders.bottom
    };
    // 99 is what the branch says, 7 what comes after it: the first one counts.
    for (condition, bottom) in [("!0", 99), ("!1", 7), ("!!1", 99), ("! !0", 7)] {
        assert_eq!(bottom_of(condition), bottom, "{condition}");
    }
    assert_eq!(bottom_of(&format!("{}1", "! ".repeat(30_000))), 99);
}

/// A folder's name is part of every lookup, so a huge one made each of them slow.
#[test]
fn a_huge_folder_name_costs_nothing() {
    let folder = "r".repeat(4 << 20);
    let mut tar = tar::Builder::new(Vec::new());
    let settings = "#include \"q\"\n".repeat(30_000);
    let mut header = tar::Header::new_gnu();
    header.set_size(settings.len() as u64);
    tar.append_data(&mut header, format!("{folder}/borders.cfg"), settings.as_bytes()).expect("a file");
    // Random enough to look like an honest archive.
    let mut x = 1_u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 24) as u8
    })
    .take(1 << 20)
    .collect();
    let mut header = tar::Header::new_gnu();
    header.set_size(noise.len() as u64);
    tar.append_data(&mut header, "noise", &noise[..]).expect("a file");
    let file = zipped(&tar.into_inner().expect("an archive"));
    let began = std::time::Instant::now();
    assert_eq!(import(&file, "T").expect_err("no theme"), Error::NotATheme);
    assert!(began.elapsed().as_secs() < 5);
}

/// Small files that once took minutes or hundreds of megabytes.
#[test]
fn little_text_makes_little_work() {
    let began = std::time::Instant::now();
    let macros = format!("#define F({}a) {}\n{}", "a,".repeat(20_000), "b ".repeat(10_000), "F(x)\n".repeat(2));
    assert!(matches!(error(&[("borders.cfg", &macros)]), Error::TooBig(_)));
    assert!(matches!(error(&[("borders.cfg", &"a\n".repeat(400_000))]), Error::TooBig(_)));

    let name = "z".repeat(60_000);
    let states = ["NORMAL", "NORMAL_ACTIVE", "HILITED_ACTIVE", "CLICKED_ACTIVE", "NORMAL_STICKY", "CLICKED"];
    let looks: String = states.iter().map(|s| format!("__{s} {name}\n")).collect();
    let looks = format!("__ICLASS BUTTON_CLOSE __BGN\n{looks}__END");
    let parts = "__BORDER_PART __BGN\n__ICLASS BUTTON_CLOSE\n__END\n".repeat(10_000);
    let borders = format!("__BORDER DEFAULT __BGN\n{parts}__END");
    assert_eq!(error(&[("borders.cfg", &borders), ("imageclasses.cfg", &looks)]), Error::NoFrame);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}
