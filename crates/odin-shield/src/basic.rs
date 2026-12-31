use base64::Engine;
use base64::prelude::BASE64_STANDARD;

pub(crate) const BASIC: &str = "\
||doubleclick.net^$third-party
||googlesyndication.com^$third-party
||googleadservices.com^$third-party
||googletagservices.com^$third-party
||google-analytics.com^$third-party
||googletagmanager.com/gtag/$third-party
||adservice.google.com^$third-party
||amazon-adsystem.com^$third-party
||adnxs.com^$third-party
||adsrvr.org^$third-party
||adform.net^$third-party
||advertising.com^$third-party
||adroll.com^$third-party
||bidswitch.net^$third-party
||casalemedia.com^$third-party
||chartbeat.com^$third-party
||chartbeat.net^$third-party
||clarity.ms^$third-party
||criteo.com^$third-party
||criteo.net^$third-party
||crwdcntrl.net^$third-party
||demdex.net^$third-party
||everesttech.net^$third-party
||fullstory.com^$third-party
||hotjar.com^$third-party
||mathtag.com^$third-party
||mc.yandex.ru^$third-party
||an.yandex.ru^$third-party
||mgid.com^$third-party
||moatads.com^$third-party
||mouseflow.com^$third-party
||omtrdc.net^$third-party
||openx.net^$third-party
||outbrain.com^$third-party
||popads.net^$third-party
||popcash.net^$third-party
||propellerads.com^$third-party
||pubmatic.com^$third-party
||quantserve.com^$third-party
||rlcdn.com^$third-party
||rubiconproject.com^$third-party
||scorecardresearch.com^$third-party
||sharethrough.com^$third-party
||smartadserver.com^$third-party
||taboola.com^$third-party
||teads.tv^$third-party
||top-fwz1.mail.ru^$third-party
||tns-counter.ru^$third-party
||yieldmo.com^$third-party
";

pub fn ready_answer(address: &str) -> Option<(String, Vec<u8>)> {
    let (kind, body) = address.strip_prefix("data:")?.split_once(";base64,")?;
    Some((kind.to_owned(), BASE64_STANDARD.decode(body).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_is_unpacked() {
        assert_eq!(ready_answer("data:text/plain;base64,b2s="), Some(("text/plain".to_owned(), b"ok".to_vec())));
        assert_eq!(ready_answer("https://a.example/"), None);
        assert_eq!(ready_answer("data:text/plain;base64,?"), None);
    }
}
