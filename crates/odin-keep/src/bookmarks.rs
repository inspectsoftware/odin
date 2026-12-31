use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

use crate::file;
use crate::sets::{TITLE, Trouble};
use crate::spaces::cut;

const READ: u64 = 50_000_000;

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<a\s[^>]*?href="([^"]+)"[^>]*>([^<]*)</a>"#).expect("a fixed pattern"));

fn plain(text: &str) -> String {
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
        .into_iter()
        .fold(text.to_owned(), |text, (code, letter)| text.replace(code, letter))
}

fn found_in(page: &str) -> Vec<(String, String)> {
    LINK.captures_iter(page)
        .filter_map(|link| {
            let url = Url::parse(&plain(&link[1])).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
            let title = cut(&plain(&link[2]), TITLE);
            let url = String::from(url);
            Some((url.clone(), if title.is_empty() { url } else { title }))
        })
        .collect()
}

pub fn read_bookmarks(path: &Path) -> Result<Vec<(String, String)>, Trouble> {
    let bytes = file::read(path, READ).map_err(|_| Trouble::Unreadable)?;
    Ok(found_in(&String::from_utf8_lossy(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exported_page_is_read() {
        let page = concat!(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><H3>Bar</H3><DL><p>\n",
            "<DT><A HREF=\"https://example.org/?a=1&amp;b=2\" ADD_DATE=\"1\" ICON=\"data:image/png;base64,AA==\">Ravens &amp; &lt;wolves&gt;</A>\n",
            "<DT><a add_date=\"1\" href=\"http://example.net\"> </a>\n",
            "<DT><A HREF=\"javascript:alert(1)\">Bad</A><DT><A HREF=\"place:sort=8\">Recent</A>\n",
        );
        let found = found_in(page);
        let expected = [("https://example.org/?a=1&b=2", "Ravens & <wolves>"), ("http://example.net/", "http://example.net/")];
        assert_eq!(found, expected.map(|(url, title)| (url.to_owned(), title.to_owned())));
        assert!(found_in("nothing here").is_empty());
    }
}
