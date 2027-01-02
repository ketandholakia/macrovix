//! Version precedence (Semantic Versioning 2.0.0) and the ranges of ADR-064.
//! Both inputs have already passed the rules of this crate.

use std::cmp::Ordering;

struct Version<'a> {
    core: [&'a str; 3],
    pre: Option<&'a str>,
}

fn parse(text: &str) -> Version<'_> {
    let text = text.split('+').next().unwrap_or(text);
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let mut parts = core.split('.');
    let core = std::array::from_fn(|_| parts.next().unwrap_or("0"));
    Version { core, pre }
}

/// Numbers have no leading zero, so a longer one is larger. No overflow.
fn numbers(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn pre_releases(a: &str, b: &str) -> Ordering {
    let numeric = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        let order = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => match (numeric(x), numeric(y)) {
                (true, true) => numbers(x, y),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => x.cmp(y),
            },
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

fn order(a: &Version<'_>, b: &Version<'_>) -> Ordering {
    let core = a.core.iter().zip(b.core).map(|(x, y)| numbers(x, y));
    core.fold(Ordering::Equal, Ordering::then)
        .then_with(|| match (a.pre, b.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => pre_releases(x, y),
        })
}

pub(crate) fn precedence(a: &str, b: &str) -> Ordering {
    order(&parse(a), &parse(b))
}

/// A comparator with no operator means exactly that version. A pre-release is
/// matched only by a range that names a pre-release of the same three numbers.
pub(crate) fn satisfies(version: &str, range: &str) -> bool {
    let version = parse(version);
    let mut pre_release_named = false;
    let all = range.split(' ').all(|comparator| {
        let (operator, text) = [">=", "<=", ">", "<", "=", "^", "~"]
            .iter()
            .find_map(|operator| Some((*operator, comparator.strip_prefix(operator)?)))
            .unwrap_or(("=", comparator));
        let bound = parse(text);
        pre_release_named |= bound.pre.is_some() && bound.core == version.core;
        let order = order(&version, &bound);
        let [major, minor, patch] = bound.core;
        match operator {
            ">=" => order != Ordering::Less,
            "<=" => order != Ordering::Greater,
            ">" => order == Ordering::Greater,
            "<" => order == Ordering::Less,
            // Changes nothing left of the first number that is not zero.
            "^" => {
                order != Ordering::Less
                    && version.core[0] == major
                    && (major != "0" || version.core[1] == minor)
                    && (major != "0" || minor != "0" || version.core[2] == patch)
            }
            "~" => order != Ordering::Less && version.core[..2] == [major, minor],
            _ => order == Ordering::Equal,
        }
    });
    all && (version.pre.is_none() || pre_release_named)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_follows_the_published_example() {
        let ascending = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.2.0",
            "1.10.0",
            "2.0.0",
            "99999999999999999999.0.0",
        ];
        for pair in ascending.windows(2) {
            assert_eq!(precedence(pair[0], pair[1]), Ordering::Less, "{pair:?}");
            assert_eq!(precedence(pair[1], pair[0]), Ordering::Greater, "{pair:?}");
        }
        assert_eq!(precedence("1.0.0+a", "1.0.0+b"), Ordering::Equal);
    }

    #[test]
    fn ranges_include_and_exclude() {
        for (range, inside, outside) in [
            ("1.2.3", "1.2.3+build", "1.2.4"),
            ("=1.2.3", "1.2.3", "1.2.2"),
            (">=1.0.0 <2.0.0", "1.9.9", "2.0.0"),
            (">1.0.0", "1.0.1", "1.0.0"),
            ("<=1.0.0", "1.0.0", "1.0.1"),
            ("^1.2.3", "1.9.0", "2.0.0"),
            ("^1.2.3", "1.2.3", "1.2.2"),
            ("^0.2.3", "0.2.9", "0.3.0"),
            ("^0.0.3", "0.0.3", "0.0.4"),
            ("~1.2.3", "1.2.9", "1.3.0"),
            (">=1.0.0-rc.1", "1.0.0-rc.2", "1.0.1-rc.1"),
            ("<2.0.0", "1.9.9", "2.0.0-rc.1"),
        ] {
            assert!(satisfies(inside, range), "{inside} in {range}");
            assert!(!satisfies(outside, range), "{outside} not in {range}");
        }
    }
}
