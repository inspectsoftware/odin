use url::Url;

use crate::permissions::{Choice, Permission, Permissions, origin_of};
use crate::record::is_web;

const SHOWN: [(Permission, &str); 4] = [
    (Permission::Camera, "Camera"),
    (Permission::Microphone, "Microphone"),
    (Permission::Geolocation, "Location"),
    (Permission::Notifications, "Notifications"),
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteInfo {
    pub url: String,
    pub host: String,
    pub origin: Option<String>,
    pub is_web: bool,
    pub is_secure: bool,
    pub permissions: Vec<(Permission, &'static str, Option<Choice>)>,
}

impl SiteInfo {
    pub fn connection(&self) -> &'static str {
        if self.is_secure { "Encrypted connection" } else { "Not encrypted. Do not enter passwords here." }
    }
}

pub fn site_info(url: &Url, failed: bool, permissions: &Permissions, private: bool) -> SiteInfo {
    let choice = |permission| permissions.choice(url, permission, private);
    let several = choice(Permission::Downloads).map(|choice| (Permission::Downloads, "Several downloads", Some(choice)));
    SiteInfo {
        url: url.as_str().to_owned(),
        host: url.host_str().unwrap_or_default().to_owned(),
        origin: origin_of(url),
        is_web: is_web(url),
        is_secure: url.scheme() == "https" && !failed,
        permissions: SHOWN.into_iter().map(|(permission, title)| (permission, title, choice(permission))).chain(several).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_of_a_site_shows_its_connection_and_answers() {
        let page = Url::parse("https://a.example/x").unwrap();
        let mut permissions = Permissions::open(None);
        permissions.set(&page, Permission::Camera, Some(Choice::Allow), false).unwrap();
        let info = site_info(&page, false, &permissions, false);
        assert_eq!((info.host.as_str(), info.connection()), ("a.example", "Encrypted connection"));
        assert_eq!(info.permissions.len(), 4);
        assert_eq!(info.permissions[0], (Permission::Camera, "Camera", Some(Choice::Allow)));
        permissions.set(&page, Permission::Downloads, Some(Choice::Deny), false).unwrap();
        assert_eq!(site_info(&page, false, &permissions, false).permissions.len(), 5);
        assert_eq!(site_info(&page, false, &permissions, true).permissions[0].2, None);
        assert!(!site_info(&page, true, &permissions, false).is_secure);
        let start = site_info(&Url::parse("odin://start/").unwrap(), false, &permissions, false);
        assert!(!start.is_web && !start.is_secure && start.origin.is_none());
    }
}
