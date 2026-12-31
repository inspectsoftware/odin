use percent_encoding::percent_decode_str;

pub fn contents_of(address: &str) -> Option<Vec<u8>> {
    let (kind, text) = address.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("data:")).and_then(|_| address[5..].split_once(','))?;
    let bytes: Vec<u8> = percent_decode_str(text).collect();
    let encoded = kind.rsplit_once(';').is_some_and(|(_, last)| last.trim().eq_ignore_ascii_case("base64"));
    if encoded { from_base64(&bytes) } else { Some(bytes) }
}

fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0_u32, 0);
    for letter in text.iter().filter(|letter| **letter != b'=' && !letter.is_ascii_whitespace()) {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_come_out_whole() {
        for (address, bytes) in [
            ("data:text/plain;base64,SHVnaW5u", b"Huginn".as_slice()),
            ("DATA:;base64,TXVuaW4=", b"Munin"),
            ("data:;charset=x;BASE64,/+8A", &[255, 239, 0]),
            ("data:;base64,TXV%75aW4%3D%0A", b"Mu\x6e\x69n"),
            ("data:text/csv;charset=utf-8,a%2Cb,c%0A1", b"a,b,c\n1"),
            ("data:,%D0%AF", "Я".as_bytes()),
            ("data:text/plain;base64,", b""),
            ("data:,", b""),
        ] {
            assert_eq!(contents_of(address).as_deref(), Some(bytes), "{address}");
        }
        for wrong in ["", "data", "data:", "data:text/plain", "дата:,a", "blob:a,b", "data:;base64,a-b"] {
            assert_eq!(contents_of(wrong), None, "{wrong}");
        }
    }
}
