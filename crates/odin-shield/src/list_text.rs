const LONGEST_CONDITION: usize = 200;
const TRUE_HERE: [&str; 4] = ["true", "ext_ublock", "env_chromium", "cap_user_stylesheet"];
const REJECT_COOKIES: &str = "www.youtube.com##+js(trusted-click-element, .eom-button-row > ytd-button-renderer.ytd-consent-bump-v2-lightbox:first-child button[aria-label], , 1000)";

pub fn looks_like_a_list(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').trim_start().starts_with(['!', '[', '#', '|', '@'])
}

fn accepts_cookies(line: &str) -> bool {
    line.split_once("##+js(trusted-click-element,")
        .is_some_and(|(sites, action)| sites.split(',').any(|site| site.trim() == "www.youtube.com") && action.contains("consent-bump"))
}

pub fn with_our_answers(text: &str) -> String {
    if !text.lines().any(accepts_cookies) {
        return text.to_owned();
    }
    let kept = text.lines().filter(|line| !accepts_cookies(line));
    kept.chain([REJECT_COOKIES]).flat_map(|line| [line, "\n"]).collect()
}

struct Condition<'a>(Vec<&'a str>);

impl<'a> Condition<'a> {
    fn read(mut text: &'a str) -> Option<Self> {
        let mut tokens = Vec::new();
        if text.len() > LONGEST_CONDITION {
            return None;
        }
        while !text.trim_start().is_empty() {
            text = text.trim_start();
            let word = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
            let length = match text.as_bytes() {
                [b'&', b'&', ..] | [b'|', b'|', ..] => 2,
                [b'!' | b'(' | b')', ..] => 1,
                _ if word > 0 => word,
                _ => return None,
            };
            let (token, rest) = text.split_at(length);
            tokens.push(token);
            text = rest;
        }
        tokens.reverse();
        Some(Self(tokens))
    }

    fn skip(&mut self, token: &str) -> bool {
        let found = self.0.last() == Some(&token);
        if found {
            self.0.pop();
        }
        found
    }

    fn any(&mut self) -> Option<bool> {
        let mut result = self.all()?;
        while self.skip("||") {
            result |= self.all()?;
        }
        Some(result)
    }

    fn all(&mut self) -> Option<bool> {
        let mut result = self.one()?;
        while self.skip("&&") {
            result &= self.one()?;
        }
        Some(result)
    }

    fn one(&mut self) -> Option<bool> {
        match self.0.pop()? {
            "!" => self.one().map(|result| !result),
            "(" => self.any().filter(|_| self.skip(")")),
            ")" | "&&" | "||" => None,
            name => Some(TRUE_HERE.contains(&name)),
        }
    }
}

fn holds(condition: &str) -> bool {
    Condition::read(condition).and_then(|mut condition| condition.any().filter(|_| condition.0.is_empty())).unwrap_or(false)
}

pub fn assemble(text: &str, include: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut blocks: Vec<bool> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        if let Some(condition) = line.strip_prefix("!#if ") {
            blocks.push(holds(condition));
        } else if line == "!#else" {
            if let Some(last) = blocks.last_mut() {
                *last = !*last;
            }
        } else if line == "!#endif" {
            blocks.pop();
        } else if blocks.contains(&false) {
            continue;
        } else if let Some(name) = line.strip_prefix("!#include ") {
            if let Some(part) = include(name.trim()) {
                result.push_str(&part);
                result.push('\n');
            }
        } else {
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_gets_no_as_the_answer_about_cookies() {
        let rule = "www.youtube.com##+js(trusted-click-element, ytd-button-renderer.ytd-consent-bump-v2-lightbox button, , 1000)";
        let shared = "m.youtube.com, www.youtube.com##+js(trusted-click-element, .consent-bump)";
        let text = with_our_answers(&format!("a.com##.ad\n{rule}\nb.com##.ad\n{rule}\n{shared}\n"));
        assert_eq!(text, format!("a.com##.ad\nb.com##.ad\n{REJECT_COOKIES}\n"));
        for same in ["a.com##.ad\n", "a.com##+js(trusted-click-element, .consent-bump)\n", ""] {
            assert_eq!(with_our_answers(same), same);
        }
    }

    #[test]
    fn conditions_are_understood() {
        for yes in ["ext_ublock", "!env_firefox", "env_firefox || env_chromium", "(env_mobile||ext_ublock)&&!false", "!!true", "true || true && false"] {
            assert!(holds(yes), "{yes}");
        }
        for no in ["", "env_mobile", "ext_ublock && env_firefox", "(true", "true)", "true true", "true &", "!", "()", "а", "true || || true", &"(".repeat(5000)] {
            assert!(!holds(no), "{no}");
        }
    }

    #[test]
    fn blocks_and_included_parts_are_assembled() {
        let text = "a\n!#if env_firefox\nb\n!#include hidden.txt\n!#if true\nc\n!#endif\n!#else\nd\n!#endif\n!#include part.txt\r\n!#include gone.txt\n!#endif\n!#else\ne";
        let mut asked = Vec::new();
        let result = assemble(text, &mut |name| {
            asked.push(name.to_owned());
            (name == "part.txt").then(|| "part".to_owned())
        });
        assert_eq!(result, "a\nd\npart\ne\n");
        assert_eq!(asked, ["part.txt", "gone.txt"]);
    }

    #[test]
    fn a_page_is_not_a_list() {
        for list in ["! Title: x", "[Adblock Plus 2.0]\n", "\u{feff}[Adblock", "\n||a.com^"] {
            assert!(looks_like_a_list(list), "{list}");
        }
        for other in ["<!DOCTYPE html>", "", "{}", "Not found"] {
            assert!(!looks_like_a_list(other), "{other}");
        }
    }
}
