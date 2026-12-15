#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Bookmark,
    Actions,
    Decisions,
    Questions,
    Ask(String),
}

pub fn parse(phrase: &str, text: &str) -> Option<Command> {
    let phrase = normalize(phrase);
    let mut phrase = words(&phrase).peekable();
    phrase.peek()?;

    let text = normalize(text);
    let mut remaining = words(&text);
    for expected in phrase {
        let spoken = remaining.next()?;
        if expected != spoken
            && (expected.chars().filter(|ch| ch.is_alphabetic()).count() < 4
                || !within_one_edit(expected, spoken))
        {
            return None;
        }
    }

    let remaining: Vec<_> = remaining.collect();
    let mut remaining = remaining.as_slice();
    while let ["please", tail @ ..] | ["can" | "could", "you", tail @ ..] = remaining {
        remaining = tail;
    }
    Some(match remaining {
        ["bookmark" | "highlight", ..] | ["mark" | "flag", "this", ..] => Command::Bookmark,
        ["actions" | "todos" | "tasks", ..] | ["action", "items", ..] | ["to", "dos", ..] => {
            Command::Actions
        }
        ["decisions", ..] | ["what", "did", "we", "decide", ..] => Command::Decisions,
        ["questions", ..] | ["open", "questions", ..] => Command::Questions,
        [_, _, _, ..] => Command::Ask(remaining.join(" ")),
        _ => return None,
    })
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|ch| match ch {
            '\'' | '’' => '\'',
            ch if ch.is_alphanumeric() => ch,
            _ => ' ',
        })
        .collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
}

fn within_one_edit(left: &str, right: &str) -> bool {
    let left_len = left.chars().count();
    let right_len = right.chars().count();
    let (short, long) = if left_len <= right_len {
        (left, right)
    } else {
        (right, left)
    };
    let mut short = short.chars();
    let mut long = long.chars();
    while let Some(ch) = short.next() {
        if Some(ch) != long.next() {
            return (left_len == right_len || Some(ch) == long.next()) && short.eq(long);
        }
    }
    long.take(2).count() <= 1
}

#[cfg(test)]
mod tests {
    use super::{Command, parse};

    const PHRASE: &str = "hey meeting";

    #[test]
    fn wake_cmd_phrase_starts_the_line() {
        assert_eq!(
            parse(PHRASE, "HEY, Meeting! Bookmark"),
            Some(Command::Bookmark)
        );
    }

    #[test]
    fn wake_cmd_phrase_mid_line_is_ignored() {
        assert_eq!(parse(PHRASE, "I said hey meeting bookmark"), None);
    }

    #[test]
    fn wake_cmd_one_edit_in_a_long_word_is_accepted() {
        for slip in ["meetting", "meetin", "meetong"] {
            assert_eq!(
                parse(PHRASE, &format!("hey {slip} tasks")),
                Some(Command::Actions)
            );
        }
        assert_eq!(parse(PHRASE, "hey meetx tasks"), None);
    }

    #[test]
    fn wake_cmd_three_letter_word_needs_an_exact_match() {
        assert_eq!(parse(PHRASE, "hay meeting bookmark"), None);
        assert_eq!(
            parse(PHRASE, "hey meeting bookmark"),
            Some(Command::Bookmark)
        );
    }

    #[test]
    fn wake_cmd_every_alias_wins_alone_and_with_trailing_words() {
        for (alias, expected) in [
            ("bookmark", Command::Bookmark),
            ("mark this", Command::Bookmark),
            ("flag this", Command::Bookmark),
            ("highlight", Command::Bookmark),
            ("action items", Command::Actions),
            ("actions", Command::Actions),
            ("to-dos", Command::Actions),
            ("todos", Command::Actions),
            ("tasks", Command::Actions),
            ("decisions", Command::Decisions),
            ("what did we decide", Command::Decisions),
            ("open questions", Command::Questions),
            ("questions", Command::Questions),
        ] {
            for suffix in ["", " this moment"] {
                assert_eq!(
                    parse(PHRASE, &format!("{PHRASE} {alias}{suffix}")).as_ref(),
                    Some(&expected),
                    "{alias}{suffix}"
                );
            }
        }
    }

    #[test]
    fn wake_cmd_polite_openers_are_skipped() {
        for opener in ["please", "can you", "could you"] {
            assert_eq!(
                parse(PHRASE, &format!("{PHRASE} {opener}, highlight")),
                Some(Command::Bookmark),
                "{opener}"
            );
        }
    }

    #[test]
    fn wake_cmd_bare_phrase_gives_none() {
        assert_eq!(parse(PHRASE, "hey meeting!"), None);
        assert_eq!(parse(PHRASE, "hey meeting please"), None);
    }

    #[test]
    fn wake_cmd_empty_or_punctuation_only_phrase_gives_none() {
        for phrase in ["", "  ", "!?", "’'"] {
            assert_eq!(parse(phrase, "’' bookmark this moment"), None);
        }
    }

    #[test]
    fn wake_cmd_ask_requires_three_words() {
        assert_eq!(
            parse(PHRASE, "Hey meeting, review TODAY’S sketch?"),
            Some(Command::Ask("review today's sketch".into()))
        );
        assert_eq!(parse(PHRASE, "hey meeting review sketches"), None);
        assert_eq!(parse(PHRASE, "hey meeting review sketches '"), None);
    }
}
