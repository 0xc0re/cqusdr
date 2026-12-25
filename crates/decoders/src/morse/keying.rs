//! Finds the most likely row of dots, dashes and gaps in the strength of a tone,
//! assuming one sending speed. Several of these run side by side and the one
//! that explains the signal best is believed.
//!
//! This is a Viterbi search over whole marks and gaps: every way of cutting the
//! signal into them is weighed by how well the strength fits and by how normal
//! their lengths are. Uneven hand sending costs a little; it does not break it.

use crate::history::History;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Dot,
    Dash,
    /// Tone too long to be Morse.
    Drone,
    /// Between the marks of one letter.
    Gap,
    LetterGap,
    WordGap,
}

/// Typical length in dots, spread (of the logarithm), range considered, and what
/// it costs to have one at all: a new letter needs more proof than a longer one.
const SHAPES: [(Part, f32, f32, f32, f32, f32); 4] = [
    (Part::Dot, 1.0, 0.25, 0.4, 1.9, 0.5),
    (Part::Dash, 3.0, 0.2, 1.8, 4.8, 0.5),
    (Part::Gap, 1.0, 0.33, 0.3, 2.2, 0.0),
    (Part::LetterGap, 3.0, 0.27, 1.7, 4.8, LETTER_COST),
];
const LETTER_COST: f32 = 1.5;
/// From this many dots a gap may end the word; anything longer is just as likely.
const WORD_GAP: f32 = 4.6;
const WORD_GAP_COST: f32 = 1.8 + LETTER_COST;
const DRONE: f32 = 4.8;
const DRONE_COST: f32 = 8.0;
/// How long the choice may still change, in dots.
const PATIENCE: f32 = 14.0;

#[derive(Debug, Clone, Copy)]
struct Step {
    score: f64,
    /// The same explanation weighed with the evidence all speeds share.
    shared: f64,
    /// Where the last part began.
    from: usize,
    part: Part,
}

#[derive(Debug, Clone, Copy)]
pub struct Piece {
    pub part: Part,
    pub from: usize,
    pub to: usize,
    /// Evidence that the tone was on, minus the cost of an odd length.
    pub sure: f32,
}

pub struct Keying {
    /// Samples per dot.
    pub dot: f32,
    lengths: Vec<(Part, Vec<(usize, f32)>)>,
    /// Running total of the evidence for "tone on".
    evidence: History<f64>,
    /// The same from the filter that suits every speed, to compare them fairly.
    shared: History<f64>,
    /// Best explanation up to each sample that ends with a mark, or with a gap.
    marks: History<Step>,
    gaps: History<Step>,
    /// Best explanations that end with a word gap or a drone, which have no longest length.
    word_gap: Step,
    drone: Step,
    settled: usize,
}

impl Keying {
    pub fn new(dot: f32) -> Self {
        let lengths = SHAPES
            .iter()
            .map(|(part, typical, spread, low, high, always)| {
                let from = (low * dot).round().max(1.0) as usize;
                let to = (high * dot).round() as usize;
                let cost = |n: usize| -((n as f32 / (typical * dot)).ln() / spread).powi(2) / 2.0 - always;
                (*part, (from..=to).map(|n| (n, cost(n))).collect())
            })
            .collect();
        let mut keying = Self {
            dot,
            lengths,
            evidence: History::new(),
            shared: History::new(),
            marks: History::new(),
            gaps: History::new(),
            word_gap: Step { score: 0.0, shared: 0.0, from: 0, part: Part::WordGap },
            drone: Step { score: f64::NEG_INFINITY, shared: f64::NEG_INFINITY, from: 0, part: Part::Drone },
            settled: 0,
        };
        keying.reset();
        keying
    }

    pub fn reset(&mut self) {
        self.evidence.clear();
        self.shared.clear();
        self.marks.clear();
        self.gaps.clear();
        self.evidence.push(0.0);
        self.shared.push(0.0);
        self.word_gap = Step { score: 0.0, shared: 0.0, from: 0, part: Part::WordGap };
        self.drone = Step { score: f64::NEG_INFINITY, shared: f64::NEG_INFINITY, from: 0, part: Part::Drone };
        self.marks.push(self.drone);
        self.gaps.push(self.word_gap);
        self.settled = 0;
    }

    /// Total score of the best explanation, against "nothing was sent".
    pub fn score(&self) -> f64 {
        let last = self.gaps.end() - 1;
        let best = match (self.marks.get(last), self.gaps.get(last)) {
            (Some(mark), Some(gap)) if mark.score > gap.score => mark,
            (_, Some(gap)) => gap,
            _ => return 0.0,
        };
        best.shared
    }

    /// `evidence` is how much likelier this sample is with the tone on than off.
    pub fn push(&mut self, evidence: f32, shared: f32) {
        let now = self.evidence.end();
        let total = self.evidence.get(now - 1).unwrap_or(0.0) + f64::from(evidence);
        let total_shared = self.shared.get(now - 1).unwrap_or(0.0) + f64::from(shared);
        self.evidence.push(total);
        self.shared.push(total_shared);
        self.drone.score += f64::from(evidence);
        self.drone.shared += f64::from(shared);
        self.begin_long(now);
        let (mut mark, mut gap) = (self.drone, self.word_gap);
        for (part, lengths) in &self.lengths {
            let is_mark = matches!(part, Part::Dot | Part::Dash);
            let before = if is_mark { &self.gaps } else { &self.marks };
            let best = if is_mark { &mut mark } else { &mut gap };
            for (length, cost) in lengths {
                let Some(from) = now.checked_sub(*length) else { break };
                let Some(step) = before.get(from) else { break };
                let cost = f64::from(*cost);
                let on = if is_mark { self.on(from, now) } else { 0.0 };
                let score = step.score + cost + on;
                if score > best.score {
                    let on = if is_mark { self.on_shared(from, now) } else { 0.0 };
                    *best = Step { score, shared: step.shared + cost + on, from, part: *part };
                }
            }
        }
        self.marks.push(mark);
        self.gaps.push(gap);
    }

    fn on(&self, from: usize, to: usize) -> f64 {
        self.evidence.get(to).unwrap_or(0.0) - self.evidence.get(from).unwrap_or(0.0)
    }

    fn on_shared(&self, from: usize, to: usize) -> f64 {
        self.shared.get(to).unwrap_or(0.0) - self.shared.get(from).unwrap_or(0.0)
    }

    /// Word gaps and drones that reach their least length now, if they beat the
    /// one already going on.
    fn begin_long(&mut self, now: usize) {
        let begun = |dots: f32| now.checked_sub((dots * self.dot) as usize);
        if let Some(from) = begun(WORD_GAP)
            && let Some(mark) = self.marks.get(from)
        {
            let cost = f64::from(WORD_GAP_COST);
            if mark.score - cost > self.word_gap.score {
                let (score, shared) = (mark.score - cost, mark.shared - cost);
                self.word_gap = Step { score, shared, from, part: Part::WordGap };
            }
        }
        if let Some(from) = begun(DRONE)
            && let Some(gap) = self.gaps.get(from)
        {
            let cost = f64::from(DRONE_COST);
            let score = gap.score - cost + self.on(from, now);
            if score > self.drone.score {
                let shared = gap.shared - cost + self.on_shared(from, now);
                self.drone = Step { score, shared, from, part: Part::Drone };
            }
        }
    }

    /// Parts that will not change any more, oldest first.
    pub fn settle(&mut self, out: &mut Vec<Piece>) {
        let mut at = self.gaps.end() - 1;
        let limit = at.saturating_sub((PATIENCE * self.dot) as usize);
        let score = |h: &History<Step>| h.get(at).map_or(f64::NEG_INFINITY, |s| s.score);
        let mut is_mark = score(&self.marks) > score(&self.gaps);
        let first = out.len();
        while at > self.settled {
            let Some(step) = (if is_mark { &self.marks } else { &self.gaps }).get(at) else { break };
            if at <= limit && step.from >= self.settled {
                let sure = if is_mark { self.on(step.from, at) as f32 } else { 0.0 };
                out.push(Piece { part: step.part, from: step.from, to: at, sure });
            } else if step.part == Part::WordGap && (self.settled..=limit).contains(&step.from) {
                // It goes on, but the word before it is finished.
                out.push(Piece { part: step.part, from: step.from, to: step.from, sure: 0.0 });
            }
            if step.from >= at {
                break;
            }
            at = step.from;
            is_mark = !is_mark;
        }
        out[first..].reverse();
        if let Some(last) = out[first..].last() {
            self.settled = last.to;
        }
        let keep = limit.saturating_sub((10.0 * self.dot) as usize);
        self.evidence.forget_before(keep);
        self.shared.forget_before(keep);
        self.marks.forget_before(keep);
        self.gaps.forget_before(keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_of_silence_or_carrier_need_no_memory() {
        for evidence in [-1.0, 1.0] {
            let mut keying = Keying::new(15.0);
            let mut pieces = Vec::new();
            for n in 0..200_000 {
                keying.push(evidence, evidence);
                if n % 25 == 0 {
                    keying.settle(&mut pieces);
                }
            }
            assert!(keying.evidence.end() - keying.evidence.first() < 2000);
            assert!(!pieces.iter().any(|p| matches!(p.part, Part::Dot | Part::Dash)));
        }
    }
}
