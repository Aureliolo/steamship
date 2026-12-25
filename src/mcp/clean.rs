use serde_json::Value;

pub const LINE_MOST: usize = 500;
pub const REPORT_MOST: usize = 20_000;

const fn is_hidden(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

fn line(text: &str) -> String {
    text.chars()
        .map(|character| if character == '\t' { ' ' } else { character })
        .filter(|character| !character.is_control() && !is_hidden(*character))
        .take(LINE_MOST)
        .collect()
}

#[must_use]
pub fn clean(text: &str) -> String {
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

#[must_use]
pub fn report(lines: &[String]) -> Vec<String> {
    let cleaned: Vec<String> = lines
        .iter()
        .flat_map(|text| text.split('\n'))
        .map(line)
        .collect();
    let mut room = REPORT_MOST;
    let kept = cleaned
        .iter()
        .rev()
        .take_while(|text| {
            room.checked_sub(text.chars().count())
                .inspect(|left| room = *left)
                .is_some()
        })
        .count();
    let left_out = cleaned.len().saturating_sub(kept);
    let note = (left_out > 0).then(|| format!("Earlier lines left out: {left_out}"));
    note.into_iter()
        .chain(cleaned.into_iter().skip(left_out))
        .collect()
}

pub(super) fn value(given: &Value) -> Value {
    match given {
        Value::String(text) => clean(text).into(),
        Value::Array(items) => items.iter().map(value).collect(),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, held)| (line(key), value(held)))
                .collect(),
        ),
        other @ (Value::Null | Value::Bool(_) | Value::Number(_)) => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_bidirectional_zero_width_and_tag_characters_are_removed() {
        for hidden in [
            '\0',
            '\r',
            '\u{1b}',
            '\u{7f}',
            '\u{9b}',
            '\u{ad}',
            '\u{61c}',
            '\u{180e}',
            '\u{200b}',
            '\u{200f}',
            '\u{2028}',
            '\u{202a}',
            '\u{202e}',
            '\u{2060}',
            '\u{2064}',
            '\u{2066}',
            '\u{206f}',
            '\u{feff}',
            '\u{e0000}',
            '\u{e0041}',
            '\u{e007f}',
        ] {
            assert_eq!(clean(&format!("a{hidden}b")), "ab", "{hidden:?}");
        }
        assert_eq!(clean("a\tb\r\nc \u{e9}\u{2014}"), "a b\nc \u{e9}\u{2014}");
    }

    #[test]
    fn a_line_is_cut_at_500_characters() {
        let long = "\u{e9}".repeat(501);
        assert_eq!(clean(&format!("{long}\n{long}")).chars().count(), 1001);
        assert_eq!(report(&[long]).concat().chars().count(), 500);
    }

    #[test]
    fn a_report_keeps_its_last_20000_characters_and_counts_what_it_left_out() {
        let lines = vec!["x".repeat(500); 40];
        assert_eq!(report(&lines), lines);
        let mut more = vec!["first".to_owned()];
        more.extend(lines.clone());
        let kept = report(&more);
        let (first, rest) = kept.split_first().unwrap();
        assert_eq!(first, "Earlier lines left out: 1");
        assert_eq!(rest, lines);
    }
}
