use std::borrow::Cow;

use percent_encoding::percent_decode_str;
use url::Url;

const FALLBACK: &str = "download";
const LONGEST: usize = 240;
const LONGEST_ENDING: usize = 24;
const NEUTRAL: &str = ".download";

const DEVICES: [&str; 8] = ["con", "prn", "aux", "nul", "conin$", "conout$", "clock$", "desktop.ini"];

const SHELL_TRICKS: [&str; 17] = [
    "appref-ms", "desklink", "library-ms", "lnk", "local", "mapimail", "mydocs", "pif", "scf", "search-ms", "searchconnector-ms",
    "settingcontent-ms", "shb", "shs", "theme", "url", "website",
];

const DANGEROUS: [&str; 102] = [
    "accde", "ace", "ade", "adp", "appinstaller", "application", "appx", "appxbundle", "bas", "bat", "cab", "chm", "cmd", "com", "cpl",
    "crt", "crx", "diagcab", "dll", "docm", "dotm", "drv", "exe", "fon", "gadget", "grp", "hlp", "hta", "img", "inf", "ins", "iqy", "iso",
    "isp", "jar", "jnlp", "js", "jse", "mad", "maf", "mag", "mam", "maq", "mar", "mas", "mat", "mau", "mav", "maw", "mda", "mdb", "mde",
    "mdt", "mdw", "mdz", "msc", "msh", "msi", "msix", "msixbundle", "msp", "mst", "ocx", "odc", "one", "ops", "pl", "potm", "ppam", "ppsm",
    "pptm", "ps1", "ps1xml", "ps2", "psd1", "psm1", "py", "pyc", "pyw", "pyz", "rdp", "reg", "scr", "sct", "slk", "sys", "vb", "vbe", "vbs",
    "vhd", "vhdx", "ws", "wsc", "wsf", "wsh", "xbap", "xlam", "xll", "xlsb", "xlsm", "xltm", "xps",
];

const ENDINGS: [(&str, &str); 33] = [
    ("application/epub+zip", "epub"),
    ("application/gzip", "gz"),
    ("application/java-archive", "jar"),
    ("application/json", "json"),
    ("application/msword", "doc"),
    ("application/pdf", "pdf"),
    ("application/rtf", "rtf"),
    ("application/vnd.ms-excel", "xls"),
    ("application/vnd.microsoft.portable-executable", "exe"),
    ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "pptx"),
    ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"),
    ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx"),
    ("application/x-7z-compressed", "7z"),
    ("application/x-msdownload", "exe"),
    ("application/xml", "xml"),
    ("application/zip", "zip"),
    ("audio/mp4", "m4a"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
    ("audio/wav", "wav"),
    ("image/avif", "avif"),
    ("image/gif", "gif"),
    ("image/jpeg", "jpg"),
    ("image/png", "png"),
    ("image/svg+xml", "svg"),
    ("image/webp", "webp"),
    ("text/calendar", "ics"),
    ("text/css", "css"),
    ("text/csv", "csv"),
    ("text/html", "html"),
    ("text/plain", "txt"),
    ("video/mp4", "mp4"),
    ("video/webm", "webm"),
];

pub fn name_for(url: &Url, disposition: Option<&str>, suggested: Option<&str>, mime: Option<&str>) -> String {
    let found = disposition
        .and_then(from_disposition)
        .or_else(|| suggested.map(str::to_owned))
        .filter(|name| !name.trim().is_empty())
        .or_else(|| from_address(url))
        .unwrap_or_default();
    let name = Some(tidy(&found)).filter(|name| !name.is_empty()).unwrap_or_else(|| FALLBACK.to_owned());
    let ending = mime.and_then(ending_of).filter(|_| ending(&name).is_none());
    finish(match ending {
        Some(ending) => format!("{name}.{ending}"),
        None => name,
    })
}

pub fn safe_name(raw: &str) -> String {
    finish(tidy(raw))
}

pub fn is_dangerous(name: &str) -> bool {
    ending(name.trim_end_matches(['.', ' '])).is_some_and(|ending| {
        let ending = ending.to_lowercase();
        DANGEROUS.contains(&ending.as_str()) || SHELL_TRICKS.contains(&ending.as_str())
    })
}

pub(crate) fn numbered(name: &str, number: usize) -> String {
    match (number, split(name)) {
        (0, _) => name.to_owned(),
        (_, (stem, Some(ending))) => format!("{stem} ({number}).{ending}"),
        (_, (stem, None)) => format!("{stem} ({number})"),
    }
}

pub(crate) fn fitted(name: &str, room: usize) -> String {
    match units(name) <= room {
        true => name.to_owned(),
        false => finish(shortened(name, room.max(LONGEST_ENDING) - NEUTRAL.len())),
    }
}

fn shortened(name: &str, room: usize) -> String {
    if units(name) <= room {
        return name.to_owned();
    }
    match split(name) {
        (stem, Some(ending)) if units(ending) <= LONGEST_ENDING && units(ending) + 1 < room => {
            format!("{}.{ending}", cut(stem, room - units(ending) - 1))
        }
        _ => cut(name, room).to_owned(),
    }
}

fn tidy(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).map(str::trim).find(|part| !part.is_empty()).unwrap_or_default();
    let visible: String = last.chars().filter(|sign| !is_invisible(*sign)).map(replace).collect();
    let spaced = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    spaced.trim_end_matches(['.', ' ']).to_owned()
}

fn finish(name: String) -> String {
    let cut = shortened(&name, LONGEST - NEUTRAL.len());
    let mut name = cut.trim_end_matches(['.', ' ']).to_owned();
    if name.is_empty() {
        name = FALLBACK.to_owned();
    }
    if is_reserved(&name) {
        name.insert(0, '_');
    }
    if is_shell_trick(&name) {
        name.push_str(NEUTRAL);
    }
    name
}

fn replace(sign: char) -> char {
    match sign {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        '\u{2800}' | '\u{3164}' | '\u{115F}' | '\u{1160}' | '\u{FFA0}' => ' ',
        sign if sign.is_control() => ' ',
        sign => sign,
    }
}

fn is_invisible(sign: char) -> bool {
    matches!(
        sign,
        '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

fn is_reserved(name: &str) -> bool {
    let name = name.to_lowercase();
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let numbered = ["com", "lpt"].iter().filter_map(|port| stem.strip_prefix(port)).any(|rest| {
        let mut signs = rest.chars();
        matches!((signs.next(), signs.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    });
    numbered || DEVICES.contains(&stem) || DEVICES.contains(&name.as_str())
}

fn is_shell_trick(name: &str) -> bool {
    ending(name).is_some_and(|ending| SHELL_TRICKS.contains(&ending.to_lowercase().as_str()) || (ending.starts_with('{') && ending.ends_with('}')))
}

fn split(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((stem, ending)) if !ending.is_empty() => (stem, Some(ending)),
        _ => (name, None),
    }
}

fn ending(name: &str) -> Option<&str> {
    split(name).1
}

fn ending_of(mime: &str) -> Option<&'static str> {
    let kind = mime.split(';').next()?.trim().to_ascii_lowercase();
    ENDINGS.iter().find(|(known, _)| *known == kind).map(|(_, ending)| *ending)
}

pub(crate) fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn cut(text: &str, room: usize) -> &str {
    let mut used = 0;
    let end = text.char_indices().find(|(_, sign)| {
        used += sign.len_utf16();
        used > room
    });
    end.map_or(text, |(at, _)| &text[..at])
}

fn from_address(url: &Url) -> Option<String> {
    let last = url.path_segments()?.rfind(|part| !part.is_empty())?;
    Some(percent_decode_str(last).decode_utf8_lossy().into_owned())
}

fn from_disposition(header: &str) -> Option<String> {
    let fields = fields(header);
    let value = |wanted: &str| fields.iter().find(|(key, _)| key.eq_ignore_ascii_case(wanted)).map(|(_, value)| value.as_str());
    value("filename*").and_then(extended).or_else(|| {
        let plain = value("filename")?;
        Some(percent_decode_str(plain).decode_utf8().unwrap_or(Cow::Borrowed(plain)).into_owned())
    })
}

fn extended(value: &str) -> Option<String> {
    let mut pieces = value.splitn(3, '\'');
    let (charset, _, text) = (pieces.next()?, pieces.next()?, pieces.next()?);
    let bytes: Vec<u8> = percent_decode_str(text).collect();
    match charset.to_ascii_lowercase().as_str() {
        "utf-8" => String::from_utf8(bytes).ok(),
        "iso-8859-1" => Some(bytes.into_iter().map(char::from).collect()),
        _ => None,
    }
}

fn fields(header: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut signs = header.chars().peekable();
    while let Some(sign) = signs.next() {
        if sign != ';' {
            continue;
        }
        let mut key = String::new();
        while let Some(sign) = signs.next_if(|sign| !matches!(sign, '=' | ';')) {
            key.push(sign);
        }
        if signs.next_if_eq(&'=').is_none() {
            continue;
        }
        while signs.next_if(|sign| sign.is_whitespace()).is_some() {}
        let mut value = String::new();
        if signs.next_if_eq(&'"').is_some() {
            while let Some(sign) = signs.next().filter(|sign| *sign != '"') {
                value.extend(if sign == '\\' { signs.next() } else { Some(sign) });
            }
        } else {
            while let Some(sign) = signs.next_if(|sign| *sign != ';') {
                value.push(sign);
            }
            value.truncate(value.trim_end().len());
        }
        found.push((key.trim().to_owned(), value));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(address: &str, disposition: Option<&str>, suggested: Option<&str>, mime: Option<&str>) -> String {
        name_for(&Url::parse(address).unwrap(), disposition, suggested, mime)
    }

    #[test]
    fn names_come_from_the_header_then_the_page_then_the_address() {
        let address = "https://a.example/files/raven%20one.zip?x=1";
        assert_eq!(name(address, None, None, None), "raven one.zip");
        assert_eq!(name(address, None, Some("two.zip"), None), "two.zip");
        assert_eq!(name(address, Some("attachment; filename=three.zip"), Some("two.zip"), None), "three.zip");
        assert_eq!(name(address, Some("attachment"), None, None), "raven one.zip");
        assert_eq!(name(address, Some("attachment; filename=\"\""), None, None), "raven one.zip");
        assert_eq!(name("https://a.example/", None, None, Some("text/html; charset=utf-8")), "download.html");
        assert_eq!(name("https://a.example/get", None, None, Some("application/pdf")), "get.pdf");
        assert_eq!(name("https://a.example/get.php", None, None, Some("application/pdf")), "get.php");
        assert_eq!(name("https://a.example/%FF%FE.bin", None, None, None), "\u{FFFD}\u{FFFD}.bin");
    }

    #[test]
    fn the_header_is_read_as_the_standards_say() {
        let read = |header| from_disposition(header);
        assert_eq!(read(r#"attachment; filename="a \"b\"; c.txt"; size=1"#).unwrap(), r#"a "b"; c.txt"#);
        assert_eq!(read("attachment; filename=\"plain.txt\"; filename*=UTF-8''%D0%B2%D0%BE%D1%80%D0%BE%D0%BD.txt").unwrap(), "ворон.txt");
        assert_eq!(read("attachment; FileName*=iso-8859-1'de'%FCber.txt; filename=x").unwrap(), "über.txt");
        assert_eq!(read("attachment; filename*=UTF-8''%FF; filename=kept.txt").unwrap(), "kept.txt");
        assert_eq!(read("attachment; filename*=koi8-r''%C1; filename = kept.txt ").unwrap(), "kept.txt");
        assert_eq!(read("attachment; filename=\"a%20b.txt\"").unwrap(), "a b.txt");
        assert_eq!(read("attachment; filename=\"open").unwrap(), "open");
        assert_eq!(read("attachment; filename=\"end\\").unwrap(), "end");
        for nothing in ["", ";", ";;;=", "attachment; filename", "inline;name=x", "filename*=UTF-8''x"] {
            assert_eq!(read(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn hostile_names_become_harmless() {
        for (raw, safe) in [
            ("..\\..\\Windows\\evil.exe", "evil.exe"),
            ("../../etc/passwd", "passwd"),
            ("C:\\", "C_"),
            ("a:b.txt", "a_b.txt"),
            ("notes.txt::$DATA", "notes.txt__$DATA"),
            ("photo\u{202E}gpj.exe", "photogpj.exe"),
            ("photo.jpg                                   .exe", "photo.jpg .exe"),
            ("photo.jpg\u{3164}\u{2800}\u{a0}.exe", "photo.jpg .exe"),
            ("evil.exe. . .", "evil.exe"),
            ("evil.exe\u{200B}", "evil.exe"),
            ("line\r\nbreak\0.txt", "line break .txt"),
            ("CON", "_CON"),
            ("nul .tar.gz", "_nul .tar.gz"),
            ("COM¹.txt", "_COM¹.txt"),
            ("com10.txt", "com10.txt"),
            ("Desktop.INI", "_Desktop.INI"),
            ("game.LNK", "game.LNK.download"),
            ("x.scf", "x.scf.download"),
            ("x.url", "x.url.download"),
            ("x.{645FF040-5081-101B-9F08-00AA002F954E}", "x.{645FF040-5081-101B-9F08-00AA002F954E}.download"),
            ("", "download"),
            ("...", "download"),
            ("///", "download"),
            (".gitignore", ".gitignore"),
        ] {
            assert_eq!(safe_name(raw), safe, "{raw:?}");
        }
        assert_eq!(name("https://a.example/%2e%2e%5c%2e%2e%2fevil.exe", None, None, None), "evil.exe");
        assert_eq!(name("https://a.example/x", None, Some("nul"), Some("text/plain")), "_nul.txt");
    }

    #[test]
    fn long_names_keep_their_ending_and_cannot_hide_one() {
        let long = safe_name(&format!("{}.pdf", "ю".repeat(400)));
        assert!(units(&long) <= LONGEST && long.ends_with("ю.pdf"));
        for length in 180..260 {
            let cut = safe_name(&format!("{}.lnk{}", "a".repeat(length), "b".repeat(300)));
            assert!(units(&cut) <= LONGEST && !is_shell_trick(&cut), "{cut}");
            let cut = safe_name(&format!("{}{}", "🐦".repeat(length), ".".repeat(length)));
            assert!(units(&cut) <= LONGEST && !cut.ends_with('.'));
        }
        assert_eq!(shortened("raven.txt", 6), "ra.txt");
        assert_eq!(numbered("a.tar.gz", 2), "a.tar (2).gz");
        assert_eq!(numbered("a", 1), "a (1)");
        assert_eq!(numbered("a", 0), "a");
    }

    #[test]
    fn programs_are_dangerous_and_pictures_are_not() {
        for name in ["a.exe", "a.EXE", "a.exe. ", "a.pdf.scr", ".bat", "a.msi", "a.docm", "a.xlsm", "a.iso", "a.lnk", "a.ps1"] {
            assert!(is_dangerous(name), "{name}");
        }
        for name in ["a.pdf", "exe", "a.exe.txt", "a.zip", "a.jpg", "a", "", "a.lnk.download", "a."] {
            assert!(!is_dangerous(name), "{name}");
        }
    }
}
