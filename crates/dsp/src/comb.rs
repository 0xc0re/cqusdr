//! Recognizing household interference: many thin, faint lines at even spacing,
//! as a switching power supply makes them.

/// A thin steady line in the averaged spectrum.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    /// Position in bins, with fraction.
    pub at: f32,
    /// Power over the noise.
    pub excess: f32,
}

const MIN_TEETH: usize = 6;
/// Lines missing in a row before a comb is taken to end.
const MAX_GAP: usize = 2;
const TOLERANCE: f32 = 1.2;
/// A tooth is wiped out with everything this close to it.
const WIPED: f32 = 4.0;
/// Spacing in bins: 500 Hz to 50 kHz.
const SPACINGS: std::ops::Range<usize> = 20..2000;

/// Bins where a tooth of some comb is or should be, with the strongest tooth of
/// that comb. `lines` must be sorted by position.
pub fn teeth(lines: &[Line]) -> Vec<Line> {
    let mut left = lines.to_vec();
    let mut found = Vec::new();
    // A house may have a few such supplies.
    for _ in 0..4 {
        let Some(spacing) = common_spacing(&left) else { break };
        let combs = chains(&left, spacing);
        if combs.is_empty() {
            break;
        }
        for comb in &combs {
            left.retain(|l| !comb.iter().any(|t| (t.at - l.at).abs() < 0.01));
        }
        found.extend(combs.into_iter().flatten());
    }
    found
}

/// The distance that separates the most pairs of lines.
fn common_spacing(lines: &[Line]) -> Option<f32> {
    let mut counts = vec![0_u32; SPACINGS.end + 2];
    for (i, a) in lines.iter().enumerate() {
        for b in &lines[i + 1..] {
            let d = (b.at - a.at).round() as usize;
            if d >= SPACINGS.end {
                break;
            }
            counts[d] += 1;
        }
    }
    // A distance may fall on the border between two counts.
    let near = |d: usize| counts[d - 1] + counts[d] + counts[d + 1];
    let most = SPACINGS.map(near).max()?;
    if (most as usize) < MIN_TEETH - 1 {
        return None;
    }
    // Twice the spacing is nearly as common as the spacing itself.
    let rough = SPACINGS.into_iter().find(|d| near(*d) * 10 >= most * 7)?;
    let rough = (rough..rough + 3).max_by_key(|d| counts[*d])? as f32;
    let (mut sum, mut pairs) = (0.0, 0.0);
    for (i, a) in lines.iter().enumerate() {
        for d in lines[i + 1..].iter().map(|b| b.at - a.at).take_while(|d| *d < rough + 2.0) {
            if (d - rough).abs() < 1.5 {
                sum += d;
                pairs += 1.0;
            }
        }
    }
    (pairs > 0.0).then_some(sum / pairs)
}

fn chains(lines: &[Line], spacing: f32) -> Vec<Vec<Line>> {
    let mut used = vec![false; lines.len()];
    let mut combs = Vec::new();
    for start in 0..lines.len() {
        if used[start] {
            continue;
        }
        let mut members = vec![start];
        let mut spots = vec![lines[start].at];
        let (mut place, mut missing) = (lines[start].at, 0);
        let mut stations = Vec::new();
        while missing <= MAX_GAP {
            place += spacing;
            let from = lines.partition_point(|l| l.at < place - TOLERANCE);
            spots.push(place);
            match lines.get(from).filter(|l| l.at <= place + TOLERANCE) {
                Some(l) => {
                    // Follow the real line, so small errors don't add up.
                    place = l.at;
                    members.push(from);
                    missing = 0;
                }
                None => {
                    // A line right beside the place of a tooth that can't be seen is a station.
                    let beside = lines.partition_point(|l| l.at < place - WIPED);
                    if lines.get(beside).is_some_and(|l| l.at < place + WIPED) {
                        stations.push(place);
                    }
                    missing += 1;
                }
            }
        }
        spots.truncate(spots.len() - missing);
        if members.len() >= MIN_TEETH && members.len() * 10 >= spots.len() * 6 {
            members.iter().for_each(|i| used[*i] = true);
            let excess = members.iter().map(|i| lines[*i].excess).fold(0.0, f32::max);
            let comb = spots.iter().filter(|at| !stations.contains(at)).map(|at| Line { at: *at, excess });
            combs.push(comb.chain(members.iter().map(|i| Line { at: lines[*i].at, excess })).collect());
        }
    }
    combs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(at: &[f32]) -> Vec<Line> {
        let mut l: Vec<Line> = at.iter().map(|at| Line { at: *at, excess: 10.0 }).collect();
        l.sort_by(|a, b| a.at.total_cmp(&b.at));
        l
    }

    #[test]
    fn finds_even_spacing_among_other_lines() {
        let mut at: Vec<f32> = (0..20).filter(|i| i % 7 != 3).map(|i| 101.3 + 312.4 * i as f32).collect();
        at.extend([333.0, 1702.0, 2950.0, 4010.5]);
        let comb = teeth(&lines(&at));
        let covered = |x: f32| comb.iter().any(|t| (t.at - x).abs() < 1.5);
        for i in 0..20 {
            assert!(covered(101.3 + 312.4 * i as f32), "tooth {i}");
        }
        for x in [333.0, 1702.0, 2950.0, 4010.5] {
            assert!(!covered(x), "{x}");
        }
    }

    #[test]
    fn a_station_beside_a_hidden_tooth_is_spared() {
        let mut at: Vec<f32> = (0..20).filter(|i| *i != 8).map(|i| 101.3 + 312.4 * i as f32).collect();
        let hidden = 101.3 + 312.4 * 8.0;
        at.push(hidden + 2.0);
        let comb = teeth(&lines(&at));
        assert!(!comb.iter().any(|t| (t.at - hidden).abs() < 5.0));
        assert!(comb.iter().any(|t| (t.at - hidden - 312.4).abs() < 1.5));
    }

    #[test]
    fn unrelated_lines_are_not_a_comb() {
        assert!(teeth(&lines(&[100.0, 260.0, 545.0, 1011.0, 1203.0, 1990.0, 2544.0, 2801.0])).is_empty());
        assert!(teeth(&[]).is_empty());
    }
}
