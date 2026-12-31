mod com;
mod media;
mod own;
mod rules;
mod settings;
mod speaker;
mod synth;
mod taskbar;

pub use media::{
    ANSWER_WAIT, Button, CHOOSER_PANEL, COVER_LIMIT, Command, Cover, CoverJob, Fetched, NowPlaying, OWN_PANEL, OWN_SERVICE,
    Outcome, Page, Panel, PanelChange, Place, Player, PlayerSettings, SERVICES, SETTLE, Service, Track, clock, hook_script,
    media_script, place_text,
};
pub use own::read_wav;
pub use rules::{FIELD_SCRIPT, Field, FieldQuestion, KeyPress, KeySound, SoundRules, flipped};
pub use settings::{Kind, Pack, SoundSettings, Switch};
pub use speaker::SoundPlayer;
pub use synth::{RATE, render, render_sample};
pub use taskbar::{TASKS, Task, set_tasks};

pub const TEXTS: &[&str] = &[
    "Raven",
    "Forge",
    "Keys",
    "Quiet",
    "Dry ticks of wood and stone",
    "Small pieces of struck metal",
    "A soft mechanical keyboard",
    "Felt, barely there",
    "Mouse clicks",
    "Typing",
    "Only in text fields. The letters themselves are never passed on.",
    "A tab opens",
    "A tab closes",
    "A switch is flipped",
    "A download is finished",
    "Odin starts",
    "Asks you to sign in before it plays.",
    "Short previews until you sign in. If a page stays empty, turn off protection for the site.",
    "Not tried with Odin yet.",
    "You can look around, but songs do not play.",
    "Previews of songs only.",
    "Full songs do not play.",
    "Previous track",
    "Play",
    "Pause",
    "Next track",
    "{site}, side panel",
    "{site}, tab",
    "New tab",
    "New window",
    "New private window",
    "Clear history",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_hold_exactly_what_is_handed_out() {
        let mut handed: Vec<&str> = Vec::new();
        for pack in Pack::ALL {
            handed.extend([pack.name(), pack.note()]);
        }
        for switch in Switch::ALL {
            handed.push(switch.title());
            handed.extend(switch.note());
        }
        handed.extend(SERVICES.iter().filter_map(|service| service.note));
        for playing in [false, true] {
            handed.extend(Button::ALL.map(|button| button.text(playing)));
        }
        handed.extend([place_text(true), place_text(false)]);
        handed.extend(TASKS.map(|(_, title)| title));
        for text in &handed {
            assert!(TEXTS.contains(text), "{text}");
        }
        for text in TEXTS {
            assert!(handed.contains(text), "{text}");
        }
    }

    #[test]
    fn what_is_handed_over_can_cross_threads() {
        fn send<T: Send>() {}
        send::<SoundPlayer>();
        send::<SoundRules>();
        send::<Player>();
        send::<CoverJob>();
        send::<Cover>();
        send::<Task>();
    }
}
