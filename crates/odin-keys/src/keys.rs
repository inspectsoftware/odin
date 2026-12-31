use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::combo::{Combo, Press, held};
use crate::command::Command;

pub(crate) const ALREADY_HERE: &str = "This command already has this key.";
pub(crate) const WINDOWS_KEY: &str = "Combinations with the Windows key belong to Windows.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Run(Command),
    Tab(usize),
    LastTab,
    Workspace(usize),
}

impl Action {
    pub fn repeats(self) -> bool {
        match self {
            Self::Run(command) => command.repeats(),
            Self::Tab(_) | Self::LastTab | Self::Workspace(_) => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Waiting(String),
    Cancelled,
    Refused { combo: Option<Combo>, why: &'static str },
    Taken { combo: Combo, owner: Command },
    Free(Combo),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    own: BTreeMap<Command, Vec<Combo>>,
}

fn usable(keys: impl IntoIterator<Item = Combo>) -> Vec<Combo> {
    let mut seen = HashSet::new();
    keys.into_iter().filter(|combo| combo.is_allowed() && seen.insert(*combo)).collect()
}

impl Keys {
    pub fn keys_of(&self, command: Command) -> Vec<Combo> {
        match self.own.get(&command) {
            Some(own) => own.clone(),
            None => command.default_keys().iter().copied().filter(|combo| self.own_owner(*combo).is_none()).collect(),
        }
    }

    pub fn label(&self, command: Command) -> Option<String> {
        self.keys_of(command).first().map(|combo| combo.pretty())
    }

    pub fn find(&self, combo: Combo) -> Option<Command> {
        let by_default = |command: &Command| !self.own.contains_key(command) && command.default_keys().contains(&combo);
        self.own_owner(combo).or_else(|| Command::ALL.iter().copied().find(by_default))
    }

    pub fn action(&self, combo: Combo) -> Option<Action> {
        match (combo.tab_number(), combo.workspace_number()) {
            (Some(9), _) => Some(Action::LastTab),
            (Some(number), _) => Some(Action::Tab(number - 1)),
            (_, Some(number)) => Some(Action::Workspace(number - 1)),
            _ => self.find(combo).map(Action::Run),
        }
    }

    pub fn check(&self, command: Command, press: &Press) -> Check {
        if press.code == "Escape" {
            return Check::Cancelled;
        }
        if press.win || press.code.starts_with("Meta") {
            return Check::Refused { combo: None, why: WINDOWS_KEY };
        }
        let Some(combo) = press.combo() else {
            return Check::Waiting(held(press.ctrl, press.alt, press.shift).collect::<Vec<_>>().join("+"));
        };
        match (combo.why_not(), self.find(combo)) {
            (Some(why), _) => Check::Refused { combo: Some(combo), why },
            (None, Some(owner)) if owner == command => Check::Refused { combo: Some(combo), why: ALREADY_HERE },
            (None, Some(owner)) => Check::Taken { combo, owner },
            (None, None) => Check::Free(combo),
        }
    }

    pub fn change(&mut self, command: Command, keys: impl IntoIterator<Item = Combo>) {
        let keys = usable(keys);
        self.own.remove(&command);
        for other in self.holders(command, &keys) {
            let left = self.keys_of(other).into_iter().filter(|combo| !keys.contains(combo)).collect();
            self.put(other, left);
        }
        self.put(command, keys);
    }

    pub fn add(&mut self, command: Command, combo: Combo) {
        self.change(command, self.keys_of(command).into_iter().chain([combo]));
    }

    pub fn remove(&mut self, command: Command, combo: Combo) {
        self.change(command, self.keys_of(command).into_iter().filter(|key| *key != combo));
    }

    pub fn reset(&mut self, command: Command) {
        self.change(command, command.default_keys().iter().copied());
    }

    pub fn reset_all(&mut self) {
        self.own.clear();
    }

    pub fn is_changed(&self, command: Command) -> bool {
        self.keys_of(command) != command.default_keys()
    }

    pub fn is_any_changed(&self) -> bool {
        !self.own.is_empty()
    }

    pub fn losers_of_reset(&self, command: Command) -> Vec<Command> {
        self.holders(command, command.default_keys())
    }

    pub fn filter(&self, query: &str, translate: impl Fn(&'static str) -> String) -> Vec<Command> {
        let query = query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let fits = |command: &Command| {
            let labels = self.keys_of(*command).into_iter().map(Combo::pretty);
            let text = [translate(command.name()), command.name().into()].into_iter().chain(labels).collect::<Vec<_>>().join(" ");
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        Command::ALL.iter().copied().filter(fits).collect()
    }

    fn own_owner(&self, combo: Combo) -> Option<Command> {
        self.own.iter().find(|(_, keys)| keys.contains(&combo)).map(|(command, _)| *command)
    }

    fn holders(&self, command: Command, keys: &[Combo]) -> Vec<Command> {
        let holds = |other: &Command| *other != command && self.keys_of(*other).iter().any(|combo| keys.contains(combo));
        Command::ALL.iter().copied().filter(holds).collect()
    }

    fn put(&mut self, command: Command, keys: Vec<Combo>) {
        if keys == command.default_keys() {
            self.own.remove(&command);
        } else {
            self.own.insert(command, keys);
        }
    }

    fn from_saved(saved: &Map<String, Value>) -> Self {
        let mut keys = Self::default();
        let mut taken = HashSet::new();
        for command in Command::ALL {
            let Some(Value::Array(texts)) = saved.get(command.id()) else {
                continue;
            };
            let own = usable(texts.iter().filter_map(|text| text.as_str()?.parse().ok()));
            keys.put(*command, own.into_iter().filter(|combo| taken.insert(*combo)).collect());
        }
        keys
    }
}

impl Serialize for Keys {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let texts = |keys: &[Combo]| keys.iter().map(|combo| combo.to_string()).collect::<Vec<_>>();
        serializer.collect_map(self.own.iter().map(|(command, keys)| (command.id(), texts(keys))))
    }
}

impl<'de> Deserialize<'de> for Keys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let saved = Value::deserialize(deserializer)?;
        Ok(saved.as_object().map(Self::from_saved).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(text: &str) -> Combo {
        text.parse().unwrap()
    }

    fn read(json: &str) -> Keys {
        serde_json::from_str(json).unwrap()
    }

    fn written(keys: &Keys) -> String {
        serde_json::to_string(keys).unwrap()
    }

    fn texts(keys: &Keys, command: Command) -> Vec<String> {
        keys.keys_of(command).iter().map(|combo| combo.to_string()).collect()
    }

    fn press(code: &str) -> Press<'_> {
        Press { code, ctrl: true, ..Press::default() }
    }

    #[test]
    fn default_and_fixed_keys_are_found() {
        let keys = Keys::default();
        let action = |text| keys.action(combo(text));
        assert_eq!(action("Ctrl+T"), Some(Action::Run(Command::NewTab)));
        assert_eq!(action("Ctrl+K"), Some(Action::Run(Command::Commands)));
        assert_eq!(action("Ctrl+Shift+B"), Some(Action::Run(Command::BookmarksBar)));
        assert_eq!(action("Ctrl+Shift+O"), Some(Action::Run(Command::Bookmarks)));
        assert_eq!(action("Ctrl+1"), Some(Action::Tab(0)));
        assert_eq!(action("Ctrl+8"), Some(Action::Tab(7)));
        assert_eq!(action("Ctrl+9"), Some(Action::LastTab));
        assert_eq!(action("Alt+9"), Some(Action::Workspace(8)));
        assert_eq!(action("Ctrl+0"), Some(Action::Run(Command::ZoomReset)));
        for text in ["Ctrl+Alt+1", "Ctrl+Shift+1", "1", "T", "Ctrl+C"] {
            assert_eq!(action(text), None, "{text}");
        }
        assert!(Action::Tab(0).repeats() && Action::Run(Command::ZoomIn).repeats() && !Action::Run(Command::NewWindow).repeats());
    }

    #[test]
    fn a_key_moves_to_the_command_that_takes_it_and_comes_back() {
        let mut keys = Keys::default();
        keys.add(Command::NewWindow, combo("Ctrl+T"));
        assert_eq!(keys.find(combo("Ctrl+T")), Some(Command::NewWindow));
        assert_eq!(written(&keys), r#"{"newTab":[],"newWindow":["Ctrl+N","Ctrl+T"]}"#);
        assert_eq!(keys.label(Command::NewTab), None);
        assert_eq!(keys.losers_of_reset(Command::NewTab), [Command::NewWindow]);
        keys.reset(Command::NewTab);
        assert_eq!(keys, Keys::default());
    }

    #[test]
    fn keys_are_removed_and_reset() {
        let mut keys = Keys::default();
        keys.remove(Command::CloseTab, combo("Ctrl+W"));
        assert_eq!(texts(&keys, Command::CloseTab), ["Ctrl+F4"]);
        assert!(keys.is_changed(Command::CloseTab) && keys.is_any_changed() && !keys.is_changed(Command::NewTab));
        keys.change(Command::NewTab, ["Ctrl+Q", "Ctrl+Q", "Q", "Ctrl+1"].map(combo));
        assert_eq!(texts(&keys, Command::NewTab), ["Ctrl+Q"]);
        keys.reset_all();
        assert!(!keys.is_any_changed());
        assert_eq!(keys.find(combo("Ctrl+T")), Some(Command::NewTab));
    }

    #[test]
    fn keys_saved_before_a_default_was_added_stay_with_their_command() {
        let mut keys = read(r#"{"sidebar":["Ctrl+K"]}"#);
        assert_eq!(keys.find(combo("Ctrl+K")), Some(Command::Sidebar));
        assert_eq!(texts(&keys, Command::Commands), ["Ctrl+Shift+P"]);
        assert!(keys.is_changed(Command::Commands));
        keys.reset(Command::Commands);
        assert_eq!(keys.find(combo("Ctrl+K")), Some(Command::Commands));
        assert_eq!(written(&keys), r#"{"sidebar":[]}"#);
    }

    #[test]
    fn keys_survive_saving() {
        let mut keys = Keys::default();
        keys.add(Command::SortTabs, combo("Ctrl+Alt+Shift+S"));
        keys.add(Command::PlayPause, combo("Ctrl+W"));
        keys.remove(Command::Print, combo("Ctrl+P"));
        assert_eq!(read(&written(&keys)), keys);
        assert_eq!(written(&Keys::default()), "{}");
    }

    #[test]
    fn damaged_settings_do_no_harm() {
        for json in ["null", "[]", "7", r#""x""#, r#"{"newTab":7,"nothing":["Ctrl+Q"],"":[]}"#, r#"{"newTab":["Ctrl+T"]}"#] {
            assert_eq!(read(json), Keys::default(), "{json}");
        }
        let keys = read(r#"{"newTab":["T",null,{},"Ctrl+Q","Ctrl+Q","Ctrl+1","Ctrl+💥"],"quit":["Ctrl+Q","Ctrl+E"]}"#);
        assert_eq!(texts(&keys, Command::NewTab), ["Ctrl+Q"]);
        assert_eq!(texts(&keys, Command::Quit), ["Ctrl+E"]);
        assert_eq!(read(&written(&keys)), keys);
    }

    #[test]
    fn no_key_ever_has_two_commands() {
        let mut keys = Keys::default();
        for (step, command) in Command::ALL.iter().enumerate() {
            let victim = Command::ALL[(step * 7 + 3) % Command::ALL.len()];
            for combo in keys.keys_of(victim) {
                keys.add(*command, combo);
            }
            if step % 3 == 0 {
                keys.reset(victim);
            }
            let all: Vec<_> = Command::ALL.iter().flat_map(|command| keys.keys_of(*command)).collect();
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
            assert_eq!(read(&written(&keys)), keys);
        }
    }

    #[test]
    fn a_pressed_key_is_checked() {
        let keys = Keys::default();
        let check = |press: Press| keys.check(Command::NewTab, &press);
        assert_eq!(check(Press { shift: true, ..press("ControlLeft") }), Check::Waiting("Ctrl+Shift".into()));
        assert_eq!(check(press("Unidentified")), Check::Waiting("Ctrl".into()));
        assert_eq!(check(press("Escape")), Check::Cancelled);
        assert_eq!(check(Press { win: true, ..press("KeyE") }), Check::Refused { combo: None, why: WINDOWS_KEY });
        assert_eq!(check(press("MetaLeft")), Check::Refused { combo: None, why: WINDOWS_KEY });
        assert_eq!(check(press("KeyT")), Check::Refused { combo: Some(combo("Ctrl+T")), why: ALREADY_HERE });
        assert_eq!(check(press("KeyN")), Check::Taken { combo: combo("Ctrl+N"), owner: Command::NewWindow });
        assert_eq!(check(press("KeyE")), Check::Free(combo("Ctrl+E")));
        assert!(matches!(check(press("KeyC")), Check::Refused { combo: Some(_), .. }));
    }

    #[test]
    fn commands_are_filtered_by_name_and_key() {
        let keys = Keys::default();
        let translate = |text: &'static str| if text == "New tab" { "Новая вкладка".into() } else { text.to_string() };
        assert_eq!(keys.filter("ВКЛ нов", translate), [Command::NewTab]);
        assert_eq!(keys.filter("new tab", translate), [Command::NewTab]);
        assert_eq!(keys.filter("ctrl+h", translate), [Command::History]);
        assert_eq!(keys.filter("  ", translate), Command::ALL);
        assert_eq!(keys.filter("xyzzy", translate), []);
    }
}
