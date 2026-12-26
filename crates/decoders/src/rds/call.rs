//! What the codes mean in North America, after the standard NRSC-4-B.

/// The call sign or network behind a station's number. Those from 1000 to 1FFF may be
/// something else, because stations that send traffic messages put a 1 in front.
pub fn call(pi: u16) -> Option<String> {
    (pi & 0xF000 != 0x1000).then(|| meaning(pi)).flatten()
}

fn meaning(pi: u16) -> Option<String> {
    let [a, b, c, d] = [pi >> 12, pi >> 8 & 15, pi >> 4 & 15, pi & 15];
    match pi {
        0x1000..=0x54A7 => Some(letters('K', pi - 0x1000)),
        0x54A8..=0x994F => Some(letters('W', pi - 0x54A8)),
        0x9950..=0x9EFF => SHORT.iter().find(|(n, _)| *n == pi).map(|(_, call)| (*call).into()),
        // Numbers with a zero in some places mean something else in Europe, and are moved.
        0xAF00..=0xAFFF if c != 0xF => meaning(c << 12 | d << 8),
        0xA100..=0xAEFF => meaning(b << 12 | c << 4 | d),
        0xB000.. if [0xB, 0xD, 0xE].contains(&a) && b != 0 => {
            NETWORKS.iter().find(|(n, _)| *n == pi & 0xF0FF).map(|(_, name)| (*name).into())
        }
        _ => None,
    }
}

fn letters(first: char, n: u16) -> String {
    let letter = |n: u16| char::from(b'A' + (n % 26) as u8);
    [first, letter(n / 676), letter(n / 26), letter(n)].iter().collect()
}

/// What a station says it sends. None when it does not say.
pub fn kind(number: u16) -> Option<&'static str> {
    KINDS.get(usize::from(number)).copied().filter(|k| !k.is_empty())
}

const KINDS: [&str; 32] = [
    "",
    "News",
    "Information",
    "Sports",
    "Talk",
    "Rock",
    "Classic rock",
    "Adult hits",
    "Soft rock",
    "Top 40",
    "Country",
    "Oldies",
    "Soft music",
    "Nostalgia",
    "Jazz",
    "Classical",
    "Rhythm and blues",
    "Soft rhythm and blues",
    "Foreign language",
    "Religious music",
    "Religious talk",
    "Personality",
    "Public radio",
    "College radio",
    "Spanish talk",
    "Spanish music",
    "Hip hop",
    "",
    "",
    "Weather",
    "Emergency test",
    "Emergency",
];

const NETWORKS: [(u16, &str); 10] = [
    (0xB001, "NPR-1"),
    (0xB002, "CBC Radio One"),
    (0xB003, "CBC Radio Two"),
    (0xB004, "Radio-Canada Première Chaîne"),
    (0xB005, "Radio-Canada Espace Musique"),
    (0xB00A, "NPR-2"),
    (0xB00B, "NPR-3"),
    (0xB00C, "NPR-4"),
    (0xB00D, "NPR-5"),
    (0xB00E, "NPR-6"),
];

/// Call signs of three letters have numbers of their own.
const SHORT: [(u16, &str); 72] = [
    (0x9950, "KEX"),
    (0x9951, "KFH"),
    (0x9952, "KFI"),
    (0x9953, "KGA"),
    (0x9954, "KGO"),
    (0x9955, "KGU"),
    (0x9956, "KGW"),
    (0x9957, "KGY"),
    (0x9958, "KID"),
    (0x9959, "KIT"),
    (0x995A, "KJR"),
    (0x995B, "KLO"),
    (0x995C, "KLZ"),
    (0x995D, "KMA"),
    (0x995E, "KMJ"),
    (0x995F, "KNX"),
    (0x9960, "KOA"),
    (0x9964, "KQV"),
    (0x9965, "KSL"),
    (0x9966, "KUJ"),
    (0x9967, "KVI"),
    (0x9968, "KWG"),
    (0x996B, "KYW"),
    (0x996D, "WBZ"),
    (0x996E, "WDZ"),
    (0x996F, "WEW"),
    (0x9971, "WGL"),
    (0x9972, "WGN"),
    (0x9973, "WGR"),
    (0x9975, "WHA"),
    (0x9976, "WHB"),
    (0x9977, "WHK"),
    (0x9978, "WHO"),
    (0x997A, "WIP"),
    (0x997B, "WJR"),
    (0x997C, "WKY"),
    (0x997D, "WLS"),
    (0x997E, "WLW"),
    (0x9981, "WOC"),
    (0x9983, "WOL"),
    (0x9984, "WOR"),
    (0x9988, "WWJ"),
    (0x9989, "WWL"),
    (0x9990, "KDB"),
    (0x9991, "KGB"),
    (0x9992, "KOY"),
    (0x9993, "KPQ"),
    (0x9994, "KSD"),
    (0x9995, "KUT"),
    (0x9996, "KXL"),
    (0x9997, "KXO"),
    (0x9999, "WBT"),
    (0x999A, "WGH"),
    (0x999B, "WGY"),
    (0x999C, "WHP"),
    (0x999D, "WIL"),
    (0x999E, "WMC"),
    (0x999F, "WMT"),
    (0x99A0, "WOI"),
    (0x99A1, "WOW"),
    (0x99A2, "WRR"),
    (0x99A3, "WSB"),
    (0x99A4, "WSM"),
    (0x99A5, "KBW"),
    (0x99A6, "KCY"),
    (0x99A7, "KDF"),
    (0x99AA, "KHQ"),
    (0x99AB, "KOB"),
    (0x99B3, "WIS"),
    (0x99B4, "WJW"),
    (0x99B5, "WJZ"),
    (0x99B9, "WRC"),
];

/// The characters from 0x80 on, and a few before that differ from ASCII.
const HIGH: &str = "\
áàéèíìóòúùÑÇŞβ¡Ĳ\
âäêëîïôöûüñçşǧıĳ\
ªα©‰Ǧěňőπ€£$←↑→↓\
º¹²³±İńűµ¿÷°¼½¾§\
ÁÀÉÈÍÌÓÒÚÙŘČŠŽÐĿ\
ÂÄÊËÎÏÔÖÛÜřčšžđŀ\
ÃÅÆŒŷÝÕØÞŊŔĆŚŹŦð\
ãåæœŵýõøþŋŕćśźŧ ";

/// One character as it is sent. Whatever cannot be shown is a space.
pub fn character(byte: u8) -> char {
    match byte {
        // The table has the sign for any currency here, but stations mean dollars.
        b'$' => '$',
        b'^' => '―',
        b'`' => '‖',
        b'~' => '¯',
        b' '..=0x7E => byte.into(),
        0x80.. => HIGH.chars().nth(usize::from(byte - 0x80)).unwrap_or(' '),
        _ => ' ',
    }
}
