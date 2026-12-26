//! Finnish names for the ends of a drive, from public boundaries in this
//! crate. README.md names the sources. No position leaves the process.
use std::sync::LazyLock;

use jiff::{SignedDuration, Timestamp};

/// The municipal boundaries are generalised. Within this distance of
/// another municipality the name would be a guess.
const MARGIN_M: f64 = 150.0;
const DEGREE_M: f64 = 111_320.0;
/// How far a position can be from the gear change that it describes.
const NEAR: SignedDuration = SignedDuration::from_secs(60);
/// Faster than the car. A larger step is a jump of the receiver.
const MAX_SPEED_MS: f64 = 70.0;

#[derive(Debug, Clone, Copy)]
pub struct Fix {
    pub at: Timestamp,
    pub latitude: f64,
    pub longitude: f64,
}

struct Area {
    district: bool,
    name: &'static str,
    /// Hundred-thousandths of a degree, longitude first. Holes and islands
    /// are further rings of the same area.
    rings: Vec<Vec<(f64, f64)>>,
    low: (f64, f64),
    high: (f64, f64),
}

static AREAS: LazyLock<Vec<Area>> = LazyLock::new(|| {
    include_str!("boundaries.txt")
        .lines()
        .filter_map(parse)
        .collect()
});

/// `D|name|ring;ring`. A ring starts with a point. The other points are
/// differences from the preceding one.
fn parse(line: &'static str) -> Option<Area> {
    let mut parts = line.split('|');
    let district = match parts.next()? {
        "D" => true,
        "M" => false,
        _ => return None,
    };
    let name = parts.next()?;
    let rings: Vec<Vec<(f64, f64)>> = parts.next()?.split(';').map(ring).collect::<Option<_>>()?;
    let points = || rings.iter().flatten();
    Some(Area {
        district,
        name,
        low: points().fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1))),
        high: points().fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1))),
        rings,
    })
}

fn ring(text: &str) -> Option<Vec<(f64, f64)>> {
    let mut numbers = text.split(' ').map(str::parse::<f64>);
    let mut points = Vec::new();
    let mut last = (0.0, 0.0);
    while let Some(x) = numbers.next() {
        last = (last.0 + x.ok()?, last.1 + numbers.next()?.ok()?);
        points.push(last);
    }
    Some(points)
}

impl Area {
    /// Even-odd rule over all rings.
    fn contains(&self, (x, y): (f64, f64)) -> bool {
        if x < self.low.0 || x > self.high.0 || y < self.low.1 || y > self.high.1 {
            return false;
        }
        let mut inside = false;
        for ring in &self.rings {
            let Some(mut a) = ring.last() else { continue };
            for b in ring {
                if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
                    inside = !inside;
                }
                a = b;
            }
        }
        inside
    }
}

/// The district in Helsinki, Espoo, and Vantaa, and the municipality in
/// the rest of Finland. None abroad, at sea, and at a municipal border.
#[must_use]
pub fn name_at(latitude: f64, longitude: f64) -> Option<&'static str> {
    let find = |district, lat: f64, lon: f64| {
        let point = (lon * 1e5, lat * 1e5);
        AREAS
            .iter()
            .find(|a| a.district == district && a.contains(point))
            .map(|a| a.name)
    };
    if let Some(name) = find(true, latitude, longitude) {
        return Some(name);
    }
    let dy = MARGIN_M / DEGREE_M;
    let dx = dy / latitude.to_radians().cos();
    let name = find(false, latitude, longitude)?;
    [(dy, 0.0), (-dy, 0.0), (0.0, dx), (0.0, -dx)]
        .into_iter()
        .all(|(y, x)| find(false, latitude + y, longitude + x).is_none_or(|other| other == name))
        .then_some(name)
}

/// The name of one end of a drive. `fix` is the position nearest to the gear
/// change, and `beside` is the adjacent one inside the drive. `losses` are
/// recorded gaps as first and last instant. A late position, a loss, or a
/// jump between the two positions gives no name.
#[must_use]
pub fn name_of_end(
    boundary: Timestamp,
    fix: Fix,
    beside: Fix,
    mut losses: impl Iterator<Item = (Timestamp, Timestamp)>,
) -> Option<&'static str> {
    let seconds = beside.at.duration_since(fix.at).abs().as_secs_f64();
    let north = (beside.latitude - fix.latitude) * DEGREE_M;
    let east = (beside.longitude - fix.longitude) * DEGREE_M * fix.latitude.to_radians().cos();
    let (from, to) = (boundary.min(beside.at), boundary.max(beside.at));
    let reliable = fix.at.duration_since(boundary).abs() <= NEAR
        && north.hypot(east) <= MAX_SPEED_MS * seconds
        && !losses.any(|(first, last)| first <= to && last >= from);
    reliable
        .then(|| name_at(fix.latitude, fix.longitude))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_boundary_line_is_usable() {
        let lines = include_str!("boundaries.txt").lines().count();
        assert_eq!(AREAS.len(), lines - 1);
        assert_eq!(AREAS.iter().filter(|a| a.district).count(), 60 + 56 + 61);
        assert!(AREAS.iter().flat_map(|a| &a.rings).all(|r| r.len() > 2));
        for city in ["Helsinki", "Espoo", "Vantaa"] {
            assert!(AREAS.iter().all(|a| a.name != city));
        }
    }

    #[test]
    fn public_landmarks_get_a_district_or_a_municipality() {
        for (name, latitude, longitude) in [
            ("Kamppi", 60.1690, 24.9320),
            ("Etu-Töölö", 60.1756, 24.9310),
            ("Vuosaari", 60.2090, 25.1440),
            ("Tapiola", 60.1755, 24.8050),
            ("Espoon keskus", 60.2050, 24.6560),
            ("Tikkurila", 60.2925, 25.0440),
            ("Lentokenttä", 60.3180, 24.9630),
            ("Kauniainen", 60.2110, 24.7280),
            ("Turku", 60.4518, 22.2666),
            ("Tampere", 61.4978, 23.7610),
            ("Rovaniemi", 66.5030, 25.7290),
            ("Maarianhamina", 60.0990, 19.9400),
        ] {
            assert_eq!(name_at(latitude, longitude), Some(name));
        }
        // Tallinn, Stockholm, open sea, and an empty position.
        for (latitude, longitude) in [
            (59.4370, 24.7536),
            (59.3293, 18.0686),
            (59.6500, 23.5000),
            (0.0, 0.0),
        ] {
            assert_eq!(name_at(latitude, longitude), None);
        }
    }

    #[test]
    fn a_generalised_municipal_border_gives_no_name() {
        // Walk from Kerava to Tuusula. The names never meet.
        let names: Vec<_> = (0..200)
            .map(|i| name_at(60.4030, 25.1050 - f64::from(i) * 0.0005))
            .collect();
        assert_eq!(names[0], Some("Kerava"));
        assert_eq!(names[199], Some("Tuusula"));
        assert!(names.windows(2).all(|w| w[0] == w[1] || w.contains(&None)));
    }

    #[test]
    fn an_unreliable_position_gives_no_name() {
        let start: Timestamp = "2026-11-27T08:00:00Z".parse().unwrap();
        let fix = |seconds, latitude| Fix {
            at: start + SignedDuration::from_secs(seconds),
            latitude,
            longitude: 24.9320,
        };
        let name = |a, b, losses: &[(i64, i64)]| {
            let at = |seconds| start + SignedDuration::from_secs(seconds);
            name_of_end(start, a, b, losses.iter().map(|&(f, t)| (at(f), at(t))))
        };
        let (near, next) = (fix(4, 60.1690), fix(9, 60.1692));
        assert_eq!(name(near, next, &[]), Some("Kamppi"));
        // The same rule reads the arrival backwards.
        let arrival = name(fix(-4, 60.1690), fix(-9, 60.1692), &[]);
        assert_eq!(arrival, Some("Kamppi"));
        assert_eq!(name(fix(61, 60.1690), fix(66, 60.1692), &[]), None);
        assert_eq!(name(near, fix(9, 60.1790), &[]), None);
        assert_eq!(name(near, next, &[(-5, 1)]), None);
        assert_eq!(name(near, next, &[(20, 30)]), Some("Kamppi"));
    }
}
