//! Puts a picture together from its lines and hands it to the gallery once it
//! is finished: when the next one begins, no more lines come, or the decoder ends.

use super::{Gallery, Item, Kind};
use cq_proto::{At, Decoded, Epoch, Payload, privacy::Topic};
use std::sync::Arc;

const WIDEST: usize = 2048;
const MOST_LINES: usize = 4000;
/// Less of a picture says nothing.
const LEAST_LINES: usize = 60;
/// A chart's lines lie closer together than its dots, by this much.
const FAX_LINE: f64 = 1200.0 / 1810.0;
/// How far apart the darkest and the lightest spot are at least.
const LEAST_CONTRAST: u8 = 32;

pub struct Drawing {
    gallery: Arc<Gallery>,
    decoder: String,
    freq_hz: f64,
    epoch: Epoch,
    asked: bool,
    hidden: bool,
    now: Option<Picture>,
}

struct Picture {
    id: u32,
    topic: Topic,
    width: usize,
    first_line: usize,
    /// Rows from the first line on. Missing ones are empty.
    rows: Vec<Vec<u8>>,
    began: At,
    last: At,
}

impl Drawing {
    /// `asked` when a listener opened the decoder.
    pub fn new(gallery: Arc<Gallery>, decoder: &str, freq_hz: f64, epoch: Epoch, asked: bool) -> Self {
        Self { gallery, decoder: decoder.into(), freq_hz, epoch, asked, hidden: false, now: None }
    }

    /// Received on a band that is only for the owner.
    pub fn hidden(self, hidden: bool) -> Self {
        Self { hidden, ..self }
    }

    /// Returns the news when this line belongs to the next picture.
    pub fn add(&mut self, item: &Decoded) -> Option<Decoded> {
        let Payload::Picture { id, width, line, rgb } = &item.payload else { return None };
        let (width, line) = (usize::from(*width), usize::from(*line));
        if !self.gallery.keeps() || width == 0 || width > WIDEST || rgb.len() != width * 3 {
            return None;
        }
        let same = |p: &Picture| p.id == *id && p.width == width && line >= p.first_line;
        let news = if self.now.as_ref().is_some_and(|p| !same(p)) { self.finish() } else { None };
        let picture = self.now.get_or_insert_with(|| Picture {
            id: *id,
            topic: item.topic,
            width,
            first_line: line,
            rows: Vec::new(),
            began: item.at,
            last: item.at,
        });
        let row = line - picture.first_line;
        if row < MOST_LINES {
            if row >= picture.rows.len() {
                picture.rows.resize(row + 1, Vec::new());
            }
            picture.rows[row].clone_from(rgb);
        }
        picture.last = item.at;
        news
    }

    /// Finish the picture if nothing was added for a while. A chart may fade for
    /// longer, and a satellite's lines come in bursts and stop while it is behind something.
    pub fn look(&mut self, now: At) -> Option<Decoded> {
        let patience_s = match self.decoder.as_str() {
            "fax" => 60,
            "meteor" => 90,
            _ => 15,
        };
        let over = |p: &Picture| now.sample.saturating_sub(p.last.sample) > patience_s * u64::from(self.epoch.rate);
        if self.now.as_ref().is_some_and(over) { self.finish() } else { None }
    }

    /// Keep what there is of the picture, and say so.
    pub fn finish(&mut self) -> Option<Decoded> {
        let picture = self.now.take()?;
        let filled = picture.rows.iter().filter(|r| !r.is_empty()).count();
        // What came of a chart in a few scraps, with nothing between them, was noise.
        let scraps = self.is_fax() && filled * 4 < picture.rows.len();
        if filled < LEAST_LINES || scraps || !has_contrast(&picture.rows) {
            return None;
        }
        let (width, height, png) =
            encode(&picture, self.is_fax()).inspect_err(|e| tracing::error!("cannot make a picture: {e}")).ok()?;
        let item = Item {
            id: 0,
            kind: Kind::Picture,
            decoder: self.decoder.clone(),
            freq_hz: self.freq_hz,
            mode: None,
            at_ms: self.epoch.time_ms(picture.began.sample),
            seconds: picture.last.sample.saturating_sub(picture.began.sample) as f32 / self.epoch.rate as f32,
            width,
            height,
            bytes: 0,
            topic: picture.topic,
            asked: self.asked,
            hidden: self.hidden,
        };
        self.gallery.add(item, &png).then(|| Decoded {
            decoder: "gallery".into(),
            at: picture.last,
            freq_hz: self.freq_hz,
            snr_db: None,
            drift: None,
            // Whoever may see the picture may know about it.
            topic: picture.topic,
            payload: Payload::Message {
                text: if self.is_fax() { "New weather chart" } else { "New picture" }.into(),
                from: None,
                to: None,
                position: None,
            },
        })
    }

    fn is_fax(&self) -> bool {
        self.decoder == "fax"
    }
}

fn has_contrast(rows: &[Vec<u8>]) -> bool {
    let bytes = || rows.iter().flatten();
    bytes().max().zip(bytes().min()).is_some_and(|(light, dark)| light - dark >= LEAST_CONTRAST)
}

fn encode(picture: &Picture, fax: bool) -> Result<(u32, u32, Vec<u8>), png::EncodingError> {
    let gray = picture.rows.iter().all(|r| r.as_chunks::<3>().0.iter().all(|[r, g, b]| r == g && g == b));
    let width = if fax { (picture.width as f64 / FAX_LINE).round() as usize } else { picture.width };
    let deep = if gray { 1 } else { 3 };
    let mut data = Vec::with_capacity(width * picture.rows.len() * deep);
    for row in &picture.rows {
        if row.is_empty() {
            data.resize(data.len() + width * deep, 0);
            continue;
        }
        for x in 0..width {
            // Between the two nearest dots, which are the same one when nothing is stretched.
            let place = ((x as f32 + 0.5) * picture.width as f32 / width as f32 - 0.5).max(0.0);
            let (left, part) = (place as usize, place.fract());
            let right = (left + 1).min(picture.width - 1);
            data.extend((0..deep).map(|c| {
                let (a, b) = (f32::from(row[left * 3 + c]), f32::from(row[right * 3 + c]));
                (a + (b - a) * part).round() as u8
            }));
        }
    }
    let (width, height) = (width as u32, picture.rows.len() as u32);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(if gray { png::ColorType::Grayscale } else { png::ColorType::Rgb });
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok((width, height, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Role;

    const RATE: u32 = 1000;

    fn line(id: u32, line: u16, second: u64, rgb: [u8; 3]) -> Decoded {
        let width = 200u16;
        // A white edge on the left, and the color.
        let rgb = (0..width).flat_map(|x| if x < 20 { [255; 3] } else { rgb }).collect();
        Decoded {
            decoder: "sstv".into(),
            at: At { epoch: 1, sample: second * u64::from(RATE) },
            freq_hz: 7e6,
            snr_db: None,
            drift: None,
            topic: Topic::HamContact,
            payload: Payload::Picture { id, width, line, rgb },
        }
    }
    fn drawing(dir: &std::path::Path, decoder: &str) -> Drawing {
        let gallery = Arc::new(Gallery::open(dir, 10_000_000).expect("opens"));
        let epoch = Epoch { id: 1, center_hz: 7e6, rate: RATE, started_ms: 1_000_000 };
        Drawing::new(gallery, decoder, 7e6, epoch, false)
    }
    fn kept(d: &Drawing) -> Vec<(Item, Vec<u8>)> {
        let items = d.gallery.list(Role::Visitor, u64::MAX, 9, |_| true);
        let read = |i: Item| {
            let path = d.gallery.find(Role::Visitor, i.id).expect("there").1;
            let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("opens")))
                .read_info()
                .expect("a PNG file");
            let mut data = vec![0; reader.output_buffer_size().expect("fits")];
            reader.next_frame(&mut data).expect("complete");
            (i, data)
        };
        items.into_iter().map(read).collect()
    }

    #[test]
    fn a_picture_from_the_owners_band_says_so() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut d = drawing(dir.path(), "sstv").hidden(true);
        for n in 0..100 {
            d.add(&line(1, n, n.into(), [9, 9, 9]));
        }
        d.finish();
        assert!(kept(&d).is_empty());
        assert_eq!(d.gallery.list(Role::Owner, u64::MAX, 9, |_| true).len(), 1);
        let again = Gallery::open(dir.path(), 10_000_000).expect("opens");
        assert!(again.list(Role::Visitor, u64::MAX, 9, |_| true).is_empty(), "nor after a restart");
    }

    #[test]
    fn a_picture_is_kept_when_the_next_begins_or_no_more_lines_come() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut d = drawing(dir.path(), "sstv");
        for n in 0..80 {
            assert!(d.add(&line(1, n, n.into(), [10, 20, 30])).is_none());
        }
        let news = d.add(&line(2, 0, 100, [0; 3])).expect("the first is finished");
        assert_eq!((news.decoder.as_str(), news.topic, news.at.sample), ("gallery", Topic::HamContact, 79_000));
        for n in 1..70 {
            // One in ten is lost.
            if n % 10 != 0 {
                d.add(&line(2, n, 100 + u64::from(n), [0; 3]));
            }
        }
        assert!(d.look(At { epoch: 1, sample: 180_000 }).is_none(), "it may go on");
        assert!(d.look(At { epoch: 1, sample: 186_000 }).is_some() && d.finish().is_none());
        let all = kept(&d);
        let (first, data) = &all[1];
        assert_eq!((first.width, first.height, first.at_ms, first.seconds), (200, 80, 1_000_000, 79.0));
        assert_eq!((data.len(), &data[..3], &data[60..63]), (200 * 80 * 3, &[255; 3][..], &[10, 20, 30][..]));
        assert_eq!((all[0].0.height, all[0].1.len()), (70, 200 * 70), "gray takes a third");
    }

    #[test]
    fn a_pass_of_a_satellite_stays_one_picture() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut d = drawing(dir.path(), "meteor");
        for burst in 0..3u16 {
            let second = u64::from(burst) * 80;
            assert!(d.look(At { epoch: 1, sample: second * u64::from(RATE) }).is_none());
            (0..40).for_each(|n| assert!(d.add(&line(1, burst * 40 + n, second, [0; 3])).is_none()));
        }
        assert!(d.look(At { epoch: 1, sample: 251_000 }).is_some());
        assert_eq!(kept(&d)[0].0.height, 120);
    }

    #[test]
    fn a_chart_gets_its_right_shape() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut d = drawing(dir.path(), "fax");
        (500..600).for_each(|n| drop(d.add(&line(1, n, n.into(), [0; 3]))));
        assert!(d.finish().is_some());
        let (item, data) = kept(&d).remove(0);
        assert_eq!((item.width, item.height), (302, 100), "tuned in late, it begins with its first line");
        assert_eq!((data[0], data[28], data[32]), (255, 255, 0));
    }

    #[test]
    fn a_chart_of_scraps_is_not_kept_and_one_that_faded_is() {
        for (each, keeps) in [(10, false), (3, true)] {
            let dir = tempfile::tempdir().expect("a folder");
            let mut d = drawing(dir.path(), "fax");
            (0..100).for_each(|n| drop(d.add(&line(1, n * each, u64::from(n), [0; 3]))));
            assert_eq!(d.finish().is_some(), keeps, "one line of {each}");
        }
    }

    #[test]
    fn scraps_blanks_and_nonsense_are_not_kept() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut d = drawing(dir.path(), "sstv");
        (0..50).for_each(|n| drop(d.add(&line(1, n, n.into(), [0; 3]))));
        (0..90).for_each(|n| drop(d.add(&line(2, n, n.into(), [255; 3]))));
        d.finish();
        for rgb in [vec![], vec![0; 599], vec![0; 601]] {
            let payload = Payload::Picture { id: 3, width: 200, line: 0, rgb };
            assert!(d.add(&Decoded { payload, ..line(3, 0, 0, [0; 3]) }).is_none());
        }
        // The last line there can be, and lines that run backwards.
        (0..90).for_each(|n| drop(d.add(&line(4, u16::MAX - n * 700, n.into(), [0; 3]))));
        assert!(d.finish().is_none() && kept(&d).is_empty());
    }
}
