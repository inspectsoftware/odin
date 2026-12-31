use std::cmp::Reverse;

const LONGEST_QUERY: usize = 100;
const LONGEST_TEXT: usize = 1000;

const LETTER: i32 = 10;
const WORD_START: i32 = 10;
const TEXT_START: i32 = 4;
const NEXT_TO_LAST: i32 = 8;
const GAP: i32 = 3;
const SKIPPED_LETTER: i32 = 1;
const IMPOSSIBLE: i32 = i32::MIN / 2;

struct Letter {
    folded: char,
    bonus: i32,
}

fn fold(letter: char) -> char {
    match letter.to_lowercase().next().unwrap_or(letter) {
        'ё' => 'е',
        lower => lower,
    }
}

fn letters(text: &str) -> Vec<Letter> {
    let mut before = None;
    text.chars()
        .take(LONGEST_TEXT)
        .map(|letter| {
            let bonus = match before.replace(letter) {
                None => WORD_START + TEXT_START,
                Some(last) if letter.is_alphanumeric() && !last.is_alphanumeric() => WORD_START,
                Some(last) if letter.is_uppercase() && last.is_lowercase() => WORD_START,
                Some(_) => 0,
            };
            Letter { folded: fold(letter), bonus }
        })
        .collect()
}

fn score(word: &[char], text: &[Letter]) -> Option<i32> {
    let (first, rest) = word.split_first()?;
    let worth = |letter: &Letter, wanted: char, before: i32| {
        if letter.folded == wanted { before + LETTER + letter.bonus } else { IMPOSSIBLE }
    };
    let mut row: Vec<i32> = text.iter().map(|letter| worth(letter, *first, 0)).collect();
    for wanted in rest {
        let mut last = IMPOSSIBLE;
        let mut across_gap = IMPOSSIBLE;
        for (letter, cell) in text.iter().zip(&mut row) {
            let before = across_gap.max(last + NEXT_TO_LAST);
            across_gap = across_gap.max(last - GAP) - SKIPPED_LETTER;
            last = std::mem::replace(cell, worth(letter, *wanted, before));
        }
    }
    row.into_iter().max().filter(|best| *best > 0)
}

fn rank(words: &[Vec<char>], text: &str, also: &str) -> Option<i32> {
    let (text, also) = (letters(text), letters(also));
    words.iter().try_fold(0, |sum, word| {
        let weaker = score(word, &also).map(|score| (score * 3 + 3) / 4);
        Some(sum + score(word, &text).max(weaker)?)
    })
}

pub fn search<T>(query: &str, items: &[T], texts: impl Fn(&T) -> (&str, &str)) -> Vec<usize> {
    let query: String = query.chars().take(LONGEST_QUERY).map(fold).collect();
    let words: Vec<Vec<char>> = query.split_whitespace().map(|word| word.chars().collect()).collect();
    if words.is_empty() {
        return (0..items.len()).collect();
    }
    let ranked = |(index, item): (usize, &T)| {
        let (text, also) = texts(item);
        rank(&words, text, also).map(|rank| (Reverse(rank), text.chars().count(), index))
    };
    let mut found: Vec<_> = items.iter().enumerate().filter_map(ranked).collect();
    found.sort_unstable();
    found.into_iter().map(|(_, _, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    fn commands(query: &str) -> Vec<Command> {
        let found = search(query, Command::ALL, |command| (command.name(), ""));
        found.into_iter().map(|index| Command::ALL[index]).collect()
    }

    fn find<'a>(query: &str, items: &[(&'a str, &str)]) -> Vec<&'a str> {
        search(query, items, |item| (item.0, item.1)).into_iter().map(|index| items[index].0).collect()
    }

    #[test]
    fn the_best_command_comes_first() {
        for (query, best) in [
            ("nt", Command::NewTab),
            ("newtab", Command::NewTab),
            ("reload", Command::Reload),
            ("set", Command::Settings),
            ("setings", Command::Settings),
            ("tab new", Command::NewTab),
            ("npw", Command::PrivateWindow),
            ("DOWN", Command::Downloads),
            ("sort", Command::SortTabs),
        ] {
            assert_eq!(commands(query).first(), Some(&best), "{query}");
        }
    }

    #[test]
    fn an_empty_query_keeps_everything_in_order() {
        assert_eq!(commands(" \t "), Command::ALL);
    }

    #[test]
    fn every_part_of_a_name_is_found() {
        for command in Command::ALL {
            for word in command.name().split_whitespace() {
                for start in 0..word.len() {
                    assert!(commands(&word[start..]).contains(command), "{}", &word[start..]);
                }
            }
        }
    }

    #[test]
    fn cyrillic_works_without_case() {
        let items = [("Закрыть вкладку", "Close tab"), ("Новая вкладка", "New tab"), ("Ещё раз", "")];
        assert_eq!(find("НОВ", &items), ["Новая вкладка"]);
        assert_eq!(find("нв", &items), ["Новая вкладка"]);
        assert_eq!(find("вкл", &items), ["Новая вкладка", "Закрыть вкладку"]);
        assert_eq!(find("ЕЩЕ", &items), ["Ещё раз"]);
        assert_eq!(find("close", &items), ["Закрыть вкладку"]);
        assert_eq!(find("новая tab", &items), ["Новая вкладка"]);
    }

    #[test]
    fn the_title_counts_more_than_the_address() {
        let items = [("Inbox", "https://mail.example/"), ("Mail", "https://a.example/"), ("Notes", "https://b.example/")];
        assert_eq!(find("mail", &items), ["Mail", "Inbox"]);
        assert_eq!(find("mail.example", &items), ["Inbox"]);
    }

    #[test]
    fn wrong_order_and_scattered_letters_are_not_found() {
        assert_eq!(find("wen", &[("New", "")]), [""; 0]);
        assert_eq!(find("tab", &[("t.............a.............b", "")]), ["t.............a.............b"]);
        assert_eq!(find("tab", &[("xt..............................xa.............................xb", "")]), [""; 0]);
    }

    #[test]
    fn hostile_text_is_harmless() {
        let long = "a".repeat(100_000);
        let strange = ["", "\0", "🦅🦅", "İıßΣ", "\u{301}\u{301}", "\u{202e}abc", &long];
        for query in strange {
            search(query, &strange, |text| (text, text));
        }
        assert_eq!(find("🦅", &[("🦅🦅", "")]), ["🦅🦅"]);
    }
}
