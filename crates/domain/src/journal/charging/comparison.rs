//! Align DC power to the usable charge clock. Only interpolate between
//! neighbouring, connected observations. Elapsed times refer to identical
//! charge levels even when neither session sampled the other's endpoints.
use super::{Detail, History, Mode, Point};
use jiff::{SignedDuration, Timestamp};

#[derive(Debug)]
pub struct Aligned {
    pub soc: Point,
    pub kw: f64,
}

#[derive(Debug)]
pub struct Shared {
    pub from_percent: f64,
    pub to_percent: f64,
    pub first_seconds: f64,
    pub second_seconds: f64,
}

#[derive(Debug)]
pub struct Comparison {
    pub first: Vec<Aligned>,
    pub second: Vec<Aligned>,
    pub shared: Option<Shared>,
}

fn power(rows: &[Point], at: Timestamp) -> Option<(usize, f64)> {
    let i = rows.partition_point(|p| p.at < at);
    let b = rows.get(i)?;
    if b.at == at {
        return Some((i, b.value));
    }
    let a = rows.get(i.checked_sub(1)?)?;
    let limit = SignedDuration::from_secs(15);
    if !b.join || at.duration_since(a.at) > limit || b.at.duration_since(at) > limit {
        return None;
    }
    let fraction = at.duration_since(a.at).as_secs_f64() / b.at.duration_since(a.at).as_secs_f64();
    let kw = a.value + fraction * (b.value - a.value);
    kw.is_finite().then_some((i, kw))
}

fn align(detail: &Detail) -> Vec<Aligned> {
    let mut trace = Vec::new();
    let mut previous = None;
    for mut soc in detail.soc.iter().copied() {
        let Some((index, kw)) = power(&detail.dc, soc.at) else {
            previous = None;
            continue;
        };
        soc.join &= previous
            .is_some_and(|last: usize| detail.dc[last..=index].iter().skip(1).all(|p| p.join));
        trace.push(Aligned { soc, kw });
        previous = Some(index);
    }
    trace
}

fn elapsed(line: &[Aligned], from: f64, to: f64) -> Option<f64> {
    let start = line.first()?.soc.at;
    let seconds = |value| {
        let i = line.partition_point(|p| p.soc.value < value);
        let b = line.get(i)?.soc;
        let t = b.at.duration_since(start).as_secs_f64();
        if b.value.total_cmp(&value).is_eq() {
            return Some(t);
        }
        let a = line.get(i.checked_sub(1)?)?.soc;
        let fraction = (b.value - value) / (b.value - a.value);
        Some(t - fraction * b.at.duration_since(a.at).as_secs_f64())
    };
    Some(seconds(to)? - seconds(from)?)
}

// A falling level is ambiguous for elapsed time. Otherwise the runs
// are ordered by charge level, so a single pass finds the widest overlap.
fn shared(first: &[Aligned], second: &[Aligned]) -> Option<Shared> {
    let runs = |line: &[Aligned]| {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (i, pair) in line.windows(2).enumerate() {
            if pair[1].soc.value < pair[0].soc.value {
                return None;
            }
            if !pair[1].soc.join {
                ranges.push(start..=i);
                start = i + 1;
            }
        }
        ranges.push(start..=line.len().checked_sub(1)?);
        Some(ranges)
    };
    let a = runs(first)?;
    let b = runs(second)?;
    let (mut i, mut j) = (0, 0);
    let mut widest = 0.0;
    let mut result = None;
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let left = first.get(x.clone())?;
        let right = second.get(y.clone())?;
        let from = left.first()?.soc.value.max(right.first()?.soc.value);
        let upper_a = left.last()?.soc.value;
        let upper_b = right.last()?.soc.value;
        let to = upper_a.min(upper_b);
        if to - from > widest {
            widest = to - from;
            result = Some(Shared {
                from_percent: from,
                to_percent: to,
                first_seconds: elapsed(left, from, to)?,
                second_seconds: elapsed(right, from, to)?,
            });
        }
        if upper_a <= upper_b {
            i += 1;
        } else {
            j += 1;
        }
    }
    result
}

/// Both selections must still identify distinct DC sessions in this read.
#[must_use]
pub fn compare(history: &History, first: Timestamp, second: Timestamp) -> Option<Comparison> {
    if first == second || history.truncated {
        return None;
    }
    let select = |at| {
        history
            .sessions
            .iter()
            .find(|s| s.event.start == at && s.mode == Mode::Dc)
    };
    let first = align(select(first)?);
    let second = align(select(second)?);
    Some(Comparison {
        shared: shared(&first, &second),
        first,
        second,
    })
}
