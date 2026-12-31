use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pack {
    Forge,
    Keys,
    Quiet,
    #[default]
    #[serde(other)]
    Raven,
}

impl Pack {
    pub const ALL: [Self; 4] = [Self::Raven, Self::Forge, Self::Keys, Self::Quiet];

    pub fn name(self) -> &'static str {
        match self {
            Self::Raven => "Raven",
            Self::Forge => "Forge",
            Self::Keys => "Keys",
            Self::Quiet => "Quiet",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Raven => "Dry ticks of wood and stone",
            Self::Forge => "Small pieces of struck metal",
            Self::Keys => "A soft mechanical keyboard",
            Self::Quiet => "Felt, barely there",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    Click,
    Key,
    Space,
    Enter,
    Back,
    TabOpen,
    TabClose,
    On,
    Off,
    Start,
    Download,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Click,
        Self::Key,
        Self::Space,
        Self::Enter,
        Self::Back,
        Self::TabOpen,
        Self::TabClose,
        Self::On,
        Self::Off,
        Self::Start,
        Self::Download,
    ];

    pub fn switch(self) -> Switch {
        match self {
            Self::Click => Switch::Click,
            Self::Key | Self::Space | Self::Enter | Self::Back => Switch::Typing,
            Self::TabOpen => Switch::TabOpen,
            Self::TabClose => Switch::TabClose,
            Self::On | Self::Off => Switch::Toggle,
            Self::Start => Switch::Start,
            Self::Download => Switch::Download,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Switch {
    Click,
    Typing,
    TabOpen,
    TabClose,
    Toggle,
    Download,
    Start,
}

impl Switch {
    pub const ALL: [Self; 7] =
        [Self::Click, Self::Typing, Self::TabOpen, Self::TabClose, Self::Toggle, Self::Download, Self::Start];

    pub fn title(self) -> &'static str {
        match self {
            Self::Click => "Mouse clicks",
            Self::Typing => "Typing",
            Self::TabOpen => "A tab opens",
            Self::TabClose => "A tab closes",
            Self::Toggle => "A switch is flipped",
            Self::Download => "A download is finished",
            Self::Start => "Odin starts",
        }
    }

    pub fn note(self) -> Option<&'static str> {
        (self == Self::Typing).then_some("Only in text fields. The letters themselves are never passed on.")
    }

    pub fn example(self) -> Kind {
        match self {
            Self::Click => Kind::Click,
            Self::Typing => Kind::Key,
            Self::TabOpen => Kind::TabOpen,
            Self::TabClose => Kind::TabClose,
            Self::Toggle => Kind::On,
            Self::Download => Kind::Download,
            Self::Start => Kind::Start,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SoundSettings {
    pub on: bool,
    #[serde(deserialize_with = "percent")]
    pub volume: u8,
    pub pack: Pack,
    pub click: bool,
    pub typing: bool,
    pub tab_open: bool,
    pub tab_close: bool,
    pub toggle: bool,
    pub start: bool,
    pub download: bool,
}

fn percent<'de, D: Deserializer<'de>>(source: D) -> Result<u8, D::Error> {
    f64::deserialize(source).map(|value| value.round().clamp(0.0, 100.0) as u8)
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            on: false,
            volume: 40,
            pack: Pack::Raven,
            click: true,
            typing: true,
            tab_open: true,
            tab_close: true,
            toggle: true,
            start: true,
            download: true,
        }
    }
}

impl SoundSettings {
    pub fn switch(&mut self, switch: Switch) -> &mut bool {
        match switch {
            Switch::Click => &mut self.click,
            Switch::Typing => &mut self.typing,
            Switch::TabOpen => &mut self.tab_open,
            Switch::TabClose => &mut self.tab_close,
            Switch::Toggle => &mut self.toggle,
            Switch::Download => &mut self.download,
            Switch::Start => &mut self.start,
        }
    }

    pub fn wants(&self, kind: Kind) -> bool {
        let mut own = *self;
        self.on && self.volume > 0 && *own.switch(kind.switch())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_silent_and_complete() {
        let settings: SoundSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, SoundSettings::default());
        assert!(Kind::ALL.iter().all(|kind| !settings.wants(*kind)));
        let on = SoundSettings { on: true, ..settings };
        assert!(Kind::ALL.iter().all(|kind| on.wants(*kind)));
        assert!(!SoundSettings { volume: 0, ..on }.wants(Kind::Click));
    }

    #[test]
    fn strange_values_are_tamed() {
        let read = |text: &str| serde_json::from_str::<SoundSettings>(text);
        assert_eq!(read(r#"{"volume":4000,"pack":"__proto__","future":1}"#).unwrap().volume, 100);
        assert_eq!(read(r#"{"volume":-3,"pack":"gone"}"#).unwrap().pack, Pack::Raven);
        assert_eq!(read(r#"{"volume":12.6}"#).unwrap().volume, 13);
        assert!(read(r#"{"volume":"loud"}"#).is_err());
        let all = SoundSettings { pack: Pack::Quiet, on: true, ..Default::default() };
        assert_eq!(read(&serde_json::to_string(&all).unwrap()).unwrap(), all);
    }

    #[test]
    fn each_switch_rules_its_own_kinds() {
        for switch in Switch::ALL {
            let mut settings = SoundSettings { on: true, ..Default::default() };
            *settings.switch(switch) = false;
            for kind in Kind::ALL {
                assert_eq!(settings.wants(kind), kind.switch() != switch);
            }
            assert_eq!(switch.example().switch(), switch);
        }
    }
}
