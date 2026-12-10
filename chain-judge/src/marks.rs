//! A value split into runs of characters, each marked when the value it is compared with holds other characters there.

use serde::Serialize;

/// A stretch of a value's characters and whether the compared value differs there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Run {
    pub text: String,
    pub differs: bool,
}

/// Splits `this` into runs, marking the characters where `other` differs.
pub fn marked(this: &str, other: &str) -> Vec<Run> {
    let a = this.chars().collect::<Vec<_>>();
    let b = other.chars().collect::<Vec<_>>();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let between = start..a.len() - end;
    let mut runs: Vec<Run> = Vec::new();
    for (i, c) in a.iter().enumerate() {
        let differs = between.contains(&i) && (a.len() != b.len() || *c != b[i]);
        match runs.last_mut() {
            Some(last) if last.differs == differs => last.text.push(*c),
            _ => runs.push(Run {
                text: c.to_string(),
                differs,
            }),
        }
    }
    runs
}

/// The value the runs spell.
#[cfg(test)]
pub fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, differs: bool) -> Run {
        Run {
            text: text.to_string(),
            differs,
        }
    }

    #[test]
    fn an_equal_value_is_one_unmarked_run() {
        assert_eq!(marked("4f2a", "4f2a"), vec![run("4f2a", false)]);
    }

    #[test]
    fn values_of_one_length_mark_each_differing_character() {
        assert_eq!(
            marked("a1c2e", "a9c8e"),
            vec![
                run("a", false),
                run("1", true),
                run("c", false),
                run("2", true),
                run("e", false)
            ]
        );
    }

    #[test]
    fn values_of_two_lengths_mark_what_lies_between_the_shared_start_and_end() {
        assert_eq!(
            marked("of 123 bytes", "of 12 bytes"),
            vec![run("of 12", false), run("3", true), run(" bytes", false)]
        );
        assert_eq!(
            marked("of 12 bytes", "of 123 bytes"),
            vec![run("of 12 bytes", false)]
        );
        assert_eq!(marked("none", "abc"), vec![run("none", true)]);
    }

    #[test]
    fn a_value_compared_with_nothing_is_marked_whole() {
        assert_eq!(marked("major 1", ""), vec![run("major 1", true)]);
        assert_eq!(marked("", "x"), Vec::<Run>::new());
    }

    #[test]
    fn the_runs_spell_the_value() {
        for (this, other) in [("abcdef", "abXdeY"), ("ab", "abcd"), ("", "")] {
            assert_eq!(plain(&marked(this, other)), this);
        }
    }
}
