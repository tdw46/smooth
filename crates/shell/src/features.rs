use crate::{
    app::App,
    state::{Page, What},
    views::topic,
};
use smooth_core::config::Config;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Action {
    Review,
    Cancel,
    Apply,
    Undo,
}

type Flag = fn(&mut Config) -> &mut bool;

const OPTIONAL: &[Flag] = &[
    |c| &mut c.general.alt_tab,
    |c| &mut c.general.mission_control,
    |c| &mut c.general.media_keys,
    |c| &mut c.general.clips_key,
    |c| &mut c.bar.title_snap,
    |c| &mut c.bar.spring_snap,
    |c| &mut c.alerts.in_pill,
    |c| &mut c.alerts.codes,
    |c| &mut c.alerts.shots,
    |c| &mut c.home.notifications,
];
const SHELL: &[Flag] = &[|c| &mut c.general.win_key, |c| &mut c.bar.enabled, |c| &mut c.general.replace_taskbar];

#[derive(Default)]
pub struct Defaults {
    pub companion: bool,
    pub reviewing: bool,
    previous: Vec<Flag>,
}

impl Defaults {
    pub fn new(companion: bool) -> Self {
        Self { companion, ..Self::default() }
    }
    pub fn applied(&self) -> bool {
        !self.previous.is_empty()
    }
    fn change(&mut self, action: Action, c: &mut Config, companion: bool) {
        match action {
            Action::Review => self.reviewing = true,
            Action::Cancel => self.reviewing = false,
            Action::Apply if self.reviewing && !self.applied() => {
                self.reviewing = false;
                for &flag in OPTIONAL.iter().chain(SHELL.iter().filter(|_| !companion)) {
                    if std::mem::take(flag(c)) {
                        self.previous.push(flag);
                    }
                }
            }
            Action::Undo => {
                self.reviewing = false;
                for flag in self.previous.drain(..) {
                    *flag(c) = true;
                }
            }
            _ => {}
        }
    }
}

impl App {
    pub fn feature_defaults(&mut self, action: Action) {
        if self.panel() != Some(&What::Settings(Page::Features)) {
            return;
        }
        let mut defaults = std::mem::take(&mut self.st.defaults);
        self.set(|cfg| defaults.change(action, cfg, crate::companion()));
        self.st.defaults = defaults;
        self.dirty |= topic::VIEW;
    }
}

#[derive(Default)]
pub struct RecentAlerts(Vec<(u64, Instant)>);

impl RecentAlerts {
    pub fn duplicate(&mut self, title: &str, body: &str, now: Instant) -> bool {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (title.trim(), body.trim()).hash(&mut hash);
        let key = hash.finish();
        self.0.retain(|v| now.saturating_duration_since(v.1) < Duration::from_secs(4));
        if self.0.iter().any(|v| v.0 == key) {
            return true;
        }
        if self.0.len() == 64 {
            self.0.remove(0);
        }
        self.0.push((key, now));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_require_confirmation_and_keep_the_companion_usable() {
        for companion in [true, false] {
            let mut c = Config::default();
            c.general.mission_control = true;
            c.general.media_keys = false;
            c.bar.order.reverse();
            c.bar.pins = Some(vec!["Notes".into()]);
            let mut original = c.clone();
            let mut d = Defaults::default();
            for a in [Action::Apply, Action::Review, Action::Cancel, Action::Apply] {
                d.change(a, &mut c, companion);
            }
            assert_eq!(c, original);
            d.change(Action::Review, &mut c, companion);
            d.change(Action::Apply, &mut c, companion);
            assert_eq!(c.general.win_key, companion);
            assert_eq!(c.bar.enabled, companion);
            assert_eq!(c.general.replace_taskbar, companion);
            assert!(!c.general.mission_control && !c.general.alt_tab && !c.reads_notifications());
            assert_eq!(original.bar.pins, c.bar.pins);
            assert_eq!(original.bar.order, c.bar.order);
            c.look.tint = 0.48;
            original.look.tint = 0.48;
            d.change(Action::Undo, &mut c, companion);
            assert_eq!(original, c);
        }
    }
    #[test]
    fn interleaved_alerts_do_not_replay() {
        let now = Instant::now();
        let mut seen = RecentAlerts::default();
        assert!(!seen.duplicate("Build", "Ready", now));
        assert!(!seen.duplicate("Update", "Ready", now));
        assert!(seen.duplicate("Build", " Ready ", now + Duration::from_secs(2)));
        assert!(!seen.duplicate("Build", "Ready", now + Duration::from_secs(4)));
    }
}
